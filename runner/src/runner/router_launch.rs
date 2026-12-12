//! @ref LLP 1038 D5 — the boot's root slots, the router's first: where a
//! launch opens, the app's `launch=` included.

use super::super::{Carried, DataSource, Runner, RunnerError};
use exact_plan::{SlotsId, Value};

impl<D: DataSource> Runner<D> {
    pub(in crate::runner) fn init_slots(
        &mut self,
        carried: Option<&Carried>,
        launch: &str,
    ) -> Result<(), RunnerError> {
        // A launch fact the kernel keeps for every commit (LLP 1060.000 D3).
        self.kernel
            .set_natural_text(crate::time::launch_natural_text());
        self.slots = vec![Value::Unit; self.plan.slots.len()];
        // @ref LLP 1060 D4 — the locale slot is the last one lowered, and an
        // initializer may call `t`: it is filled first.
        // The format slot reads it, and is filled next (LLP 1054.000.003 D6).
        let locale = self.plan.locale.map(|s| s.0 as usize);
        let format = self.plan.format.map(|s| s.0 as usize);
        let rest = (0..self.plan.slots.len()).filter(|i| Some(*i) != locale && Some(*i) != format);
        let order: Vec<usize> = locale
            .into_iter()
            .chain(format)
            .chain(rest)
            .filter(|&i| {
                let row = &self.plan.slots[i];
                row.owner.is_none() && !row.late && self.plan.router != Some(SlotsId(i as u32))
            })
            .collect();
        let mut filled = vec![false; self.plan.slots.len()];
        // The router may be a later slot: fill it before any initializer that
        // may read it.
        if let Some(slot) = self.router.as_ref().map(|context| context.slot()) {
            let name = self.plan.str(self.plan.slot(slot).name);
            let old = carried
                .and_then(|c| c.router.as_ref())
                .filter(|(n, _)| n == name)
                .map(|(_, old)| old);
            let named = match old {
                None if crate::time::launch_start()
                    && !crate::time::launch_rooted()
                    && crate::time::launch_window_name() == "main" =>
                {
                    self.named_launch(slot, &order, &mut filled, carried)?
                }
                _ => None,
            };
            let context = self
                .router
                .as_mut()
                .expect("the router's slot was read from it");
            if named.is_some() {
                context.name_launch();
            }
            self.slots[slot.0 as usize] =
                context.initial(old, named.as_deref().unwrap_or(launch))?;
        }
        for i in order {
            if !filled[i] {
                self.fill_slot(i, carried)?;
            }
        }
        Ok(())
    }

    /// Where the app's `launch=` (LLP 1038 D5) opens a launch nothing named:
    /// the router slot's initializer, read from the states it names, each
    /// filled first as it boots (its stored value, else its initializer's).
    /// The compiler refuses one that reads a state whose initializer reads
    /// the router. `None` when it names no place, or a place no route but
    /// `notfound` matches; a failure journals and leaves the start too.
    fn named_launch(
        &mut self,
        router: SlotsId,
        order: &[usize],
        filled: &mut [bool],
        carried: Option<&Carried>,
    ) -> Result<Option<String>, RunnerError> {
        let init = self.plan.slot(router).init;
        let mut reads = vec![false; self.plan.slots.len()];
        let mut bodies = vec![init];
        while let Some(code) = bodies.pop() {
            for i in crate::vm::transitive_instructions(&self.plan, self.plan.code(code)).flatten()
            {
                let at = i.args.first().map_or(usize::MAX, |&a| a as usize);
                if i.op == exact_plan::Opcode::LoadSlot && at < reads.len() && !reads[at] {
                    reads[at] = true;
                    bodies.push(self.plan.slots[at].init);
                }
            }
        }
        for &i in order {
            if reads[i] {
                self.fill_slot(i, carried)?;
                filled[i] = true;
            }
        }
        let location = match self.eval(init, &[], &[]) {
            Ok(value) => match value.as_str() {
                Some(location) => location.to_owned(),
                None => return Ok(None),
            },
            Err(e) => {
                self.log(format!(
                    "router: `launch=` failed, so the app opens at its start: {e:?}"
                ));
                return Ok(None);
            }
        };
        let context = self
            .router
            .as_ref()
            .expect("a launch is named only with a router");
        if location.is_empty() {
            Ok(None)
        } else if context.launches(&location) {
            Ok(Some(location))
        } else {
            self.log(format!(
                "router: `launch=` named {location:?}, which no route matches, so the app opens at its start"
            ));
            Ok(None)
        }
    }

    /// Fill root slot `i` at boot ([`Runner::init_slot`]); the locale and
    /// format slots take what the viewer chose or where they are.
    fn fill_slot(&mut self, i: usize, carried: Option<&Carried>) -> Result<(), RunnerError> {
        let locale = self.plan.locale.map(|s| s.0 as usize);
        let format = self.plan.format.map(|s| s.0 as usize);
        self.init_slot(i, carried)?;
        // The language the app chose (`setLocale`), else where the
        // viewer is, known at launch (`launching_with`): the locale
        // `set_place` writes, before any initializer calls `t`.
        if Some(i) == locale {
            let chosen = self.chosen_locale();
            if chosen.is_some() || crate::time::launch_place().is_some() {
                let requested = chosen.unwrap_or_else(|| self.place.locale.clone());
                if let Some(resolved) = self.plan.resolve_locale(&requested) {
                    self.slots[i] = Value::str(resolved);
                }
            }
        }
        if let (Some(i), Some(locale)) = (format.filter(|f| *f == i), locale) {
            self.slots[i] = Value::str(&self.format_locale_of(locale));
        }
        Ok(())
    }

    /// Whether the app's `launch=` named where this boot opened (LLP 1038
    /// D5): a host shows that place as it shows a link's, not its start.
    pub fn launch_named(&self) -> bool {
        self.router.as_ref().is_some_and(|r| r.launch_named())
    }
}
