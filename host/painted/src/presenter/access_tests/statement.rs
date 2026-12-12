use super::*;

fn string(words: &[i32], at: usize) -> (String, usize) {
    let n = words[at] as usize;
    let bytes: Vec<u8> = (0..n)
        .map(|k| (words[at + 1 + k / 4] as u32 >> (8 * (k % 4))) as u8)
        .collect();
    (String::from_utf8(bytes).unwrap(), at + 1 + n.div_ceil(4))
}

/// A statement as the reader reads it.
#[derive(Debug)]
pub(super) struct Told {
    pub(super) host: i32,
    pub(super) whole: bool,
    pub(super) pane: (i32, String),
    pub(super) changes: Vec<(i32, i32, f32, f32)>,
    pub(super) nodes: Vec<Node>,
}

/// A statement's words, read as the reader reads them.
pub(super) fn told(words: &[i32]) -> Told {
    let (host, whole, pane) = (words[1], words[2] == 1, words[3]);
    let (title, mut at) = string(words, 4);
    let float = |at: usize| f32::from_bits(words[at] as u32);
    let changes = (0..words[at] as usize)
        .map(|k| at + 1 + 4 * k)
        .map(|c| (words[c], words[c + 1], float(c + 2), float(c + 3)))
        .collect::<Vec<_>>();
    at += 1 + 4 * changes.len();
    let count = words[at] as usize;
    at += 1;
    let mut nodes = Vec::new();
    for _ in 0..count {
        let w = &words[at..at + 18];
        let (name, next) = string(words, at + 18);
        let (value, next) = string(words, next);
        let (hint, next) = string(words, next);
        let (test_id, next) = string(words, next);
        let (role_description, next) = string(words, next);
        let mut at_action = next + 1;
        let actions = (0..words[next])
            .map(|_| {
                let id = words[at_action];
                let (name, end) = string(words, at_action + 1);
                at_action = end;
                (id as ViewId, name)
            })
            .collect();
        nodes.push(Node {
            id: w[0],
            parent: w[1],
            view: w[2] as ViewId,
            role: w[3],
            flags: w[4],
            rect: [w[5] as f32, w[6] as f32, w[7] as f32, w[8] as f32],
            range: match (w[3], w[4] & flag::SIDEWAYS != 0) {
                (role::SCROLLER | role::LIST_BOX, true) => NodeRange::Scroll {
                    offset: (float(at + 9), 0.),
                    max: (float(at + 10), 0.),
                },
                (role::SCROLLER | role::LIST_BOX, false) => NodeRange::Scroll {
                    offset: (0., float(at + 9)),
                    max: (0., float(at + 10)),
                },
                _ => [float(at + 9), float(at + 10), float(at + 11)].into(),
            },
            set: (w[12], w[13]),
            grid: [w[14], w[15], w[16], w[17]],
            name,
            value,
            hint,
            test_id,
            role_description,
            action_owner: w[2] as ViewId,
            actions,
        });
        at = at_action;
    }
    assert_eq!(at, words.len(), "the statement is read to its end");
    Told {
        host,
        whole,
        pane: (pane, title),
        changes,
        nodes,
    }
}

pub(super) fn statement(p: &mut Presenter<Data>) -> Told {
    told(&p.reader_access(1.0, false).expect("a statement"))
}
