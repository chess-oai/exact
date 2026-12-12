//! Operation 6 (`DataSource::forgotten`) across the Rust logic byte seam (LLP 1029.000 §3).

use crate::{end, error, finish, header, read_store_pairs, store_pairs};
use exact_plan::{
    bytes::{Reader, Writer},
    Value,
};
use exact_runner::{DataSource, InFlight, Store, Target};

fn encode_opt_u64(w: &mut Writer, value: Option<u64>) {
    w.u8(u8::from(value.is_some()));
    if let Some(id) = value {
        w.u64(id);
    }
}

fn read_opt_u64(r: &mut Reader<'_>, invalid: &str) -> Result<Option<u64>, String> {
    match r.u8().map_err(error)? {
        0 => Ok(None),
        1 => Ok(Some(r.u64().map_err(error)?)),
        _ => Err(invalid.into()),
    }
}

/// Encode a `forgotten` notification with the grant-filtered store snapshot and
/// every request still in flight.
pub fn forgotten_request(store: &Store, in_flight: &[InFlight<'_>]) -> Result<Vec<u8>, String> {
    let mut w = header(6);
    w.u32(u32::try_from(store.granted().len()).map_err(error)?);
    for name in store.granted() {
        w.string(name);
    }
    let snapshot = store.call_snapshot(store.granted());
    store_pairs(&mut w, &snapshot);
    w.u32(u32::try_from(in_flight.len()).map_err(error)?);
    for flight in in_flight {
        match flight.target {
            Target::Resource(i) => {
                w.u8(1);
                w.u32(u32::try_from(i).map_err(error)?);
            }
            Target::Mutation(i) => {
                w.u8(2);
                w.u32(u32::try_from(i).map_err(error)?);
            }
            Target::Sent(i, send) => {
                w.u8(3);
                w.u32(u32::try_from(i).map_err(error)?);
                w.u64(send);
            }
        }
        w.string(flight.source);
        Value::list(flight.args.to_vec()).encode(&mut w);
        encode_opt_u64(&mut w, flight.fetch);
        encode_opt_u64(&mut w, flight.continuation);
        encode_opt_u64(&mut w, flight.call);
    }
    finish(w)
}

/// Decode and deliver an operation 6 (`forgotten`) request to `data`.
pub(crate) fn dispatch<D: DataSource>(data: &mut D, r: &mut Reader<'_>) -> Result<(), String> {
    let grant_count = r.count().map_err(error)?;
    let scope = (0..grant_count)
        .map(|_| {
            r.string()
                .map(|name| format!("secret.keep {name}"))
                .map_err(error)
        })
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    let mut store = Store::module_mirror(data.grants(), read_store_pairs(r)?);
    let count = r.count().map_err(error)?;
    let mut decoded = Vec::with_capacity(count);
    for _ in 0..count {
        let target = match r.u8().map_err(error)? {
            1 => Target::Resource(r.u32().map_err(error)? as usize),
            2 => Target::Mutation(r.u32().map_err(error)? as usize),
            3 => Target::Sent(r.u32().map_err(error)? as usize, r.u64().map_err(error)?),
            _ => return Err("invalid in-flight target tag".into()),
        };
        let source = r.string().map_err(error)?;
        let Value::List(args) = Value::decode(r).map_err(error)? else {
            return Err("arguments must be a list".into());
        };
        let fetch = read_opt_u64(r, "invalid fetch tag")?;
        let continuation = read_opt_u64(r, "invalid continuation tag")?;
        let call = read_opt_u64(r, "invalid call id tag")?;
        decoded.push((target, source, args, fetch, continuation, call));
    }
    end(r)?;
    let view: Vec<InFlight<'_>> = decoded
        .iter()
        .map(
            |(target, source, args, fetch, continuation, call)| InFlight {
                target: *target,
                source,
                args,
                fetch: *fetch,
                continuation: *continuation,
                call: *call,
            },
        )
        .collect();
    store.with_grants(&scope, |store| data.forgotten(store, &view));
    Ok(())
}
