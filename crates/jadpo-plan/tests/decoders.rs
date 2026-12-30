//! The runtime plan's reader held to serde's (roadmap chunk 9.4c):
//! `RuntimePlan::decode` reads a plan with code of its own, small enough for
//! a Worker to compile as it starts, and [`crate::serde_reader`] is the
//! reader it replaced. Whatever the bytes, both must read an equal plan or
//! refuse them for the same reason, in the same words.

use jadpo_db::{Database, Project};
use jadpo_plan::Plan;
use jadpo_std::canonical::{DEPTH, Error};
use jadpo_std::{Constant, RuntimePlan, Unreadable};

use crate::serde_reader;
use crate::syntax_examples as examples;

/// Reads `bytes` both ways, and gives what they agree on.
fn both(bytes: &[u8], what: &dyn Fn() -> String) -> Result<RuntimePlan, Unreadable> {
    let ours = RuntimePlan::decode(bytes);
    let serdes = serde_reader::decode(bytes);
    match (&ours, &serdes) {
        (Ok(ours), Ok(serdes)) => assert!(ours == serdes, "{}: two plans read", what()),
        (Err(ours), Err(serdes)) => assert_eq!(ours, serdes, "{}: two refusals", what()),
        _ => panic!(
            "{}: one reader refuses what the other reads: ours {:?}, serde's {:?}",
            what(),
            ours.err(),
            serdes.err()
        ),
    }
    ours
}

fn encoded(db: &Database, project: Project) -> Vec<u8> {
    Plan::build(db, project)
        .runtime()
        .encode()
        .expect("the plan has a canonical form")
}

/// The plan's bytes of every teaching example and every benchmark's app, by
/// folder, the shortest first.
fn plans() -> Vec<(String, Vec<u8>)> {
    let root = examples::root();
    let mut folders: Vec<_> = std::fs::read_dir(root.join("examples"))
        .expect("examples/")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    for benchmark in [
        "golden-todo",
        "helpdesk",
        "fixtures/todo",
        "fixtures/deliveries",
        "fixtures/connected-deliveries",
    ] {
        folders.push(root.join("benchmarks").join(benchmark));
    }
    let mut plans: Vec<(String, Vec<u8>)> = folders
        .into_iter()
        .filter(|folder| folder.join("app.jadpo").is_file())
        .map(|folder| {
            let loaded = jadpo_db::load(&folder);
            let name = folder.strip_prefix(&root).unwrap_or(&folder);
            (
                name.display().to_string(),
                encoded(&loaded.db, loaded.project),
            )
        })
        .collect();
    plans.sort_by_key(|(name, bytes)| (bytes.len(), name.clone()));
    assert!(plans.len() >= 33, "the plans were found: {}", plans.len());
    plans
}

/// A small generator of its own (SplitMix64), so a failure's seed gives the
/// same change again.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }
}

/// `bytes` with one to three changes after the header: a byte set, a bit
/// turned, a byte added or taken away, or a run copied elsewhere.
fn changed(bytes: &[u8], random: &mut Random) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let start = RuntimePlan::HEADER.len();
    for _ in 0..=random.below(3) {
        let at = start + random.below(bytes.len() - start);
        match random.below(6) {
            // Numbers a length, a tag or a variant is wrong at.
            0 => bytes[at] = [0, 1, 2, 0x7f, 0x80, 0xff][random.below(6)],
            1 => bytes[at] = random.next() as u8,
            2 => bytes[at] ^= 1 << random.below(8),
            3 => bytes.insert(at, random.next() as u8),
            4 => {
                bytes.remove(at);
            }
            _ => {
                let from = start + random.below(bytes.len() - start);
                let run = bytes[from..].iter().take(random.below(12)).copied();
                let run: Vec<u8> = run.collect();
                bytes.splice(at..at, run);
            }
        }
    }
    bytes
}

#[test]
fn both_readers_read_every_plan_alike() {
    for (name, bytes) in plans() {
        let read = both(&bytes, &|| name.clone());
        assert!(read.is_ok(), "{name}: {:?}", read.err());
    }
}

#[test]
fn both_readers_refuse_a_plan_cut_short_anywhere_alike() {
    let plans = plans();
    // Every cut of the shortest plans, and cuts all through the longest.
    for (name, bytes) in &plans[..3] {
        for end in 0..bytes.len() {
            let what = || format!("{name} cut to {end} bytes");
            // Without its dev and test section a plan is whole.
            let _ = both(&bytes[..end], &what);
        }
    }
    let (name, bytes) = plans.last().expect("a plan");
    for end in (0..bytes.len()).step_by(bytes.len() / 200) {
        let _ = both(&bytes[..end], &|| format!("{name} cut to {end} bytes"));
    }
}

#[test]
fn both_readers_take_changed_bytes_alike() {
    let (mut read, mut refused) = (0u32, 0u32);
    let mut reasons = std::collections::BTreeSet::new();
    for (index, (name, bytes)) in plans().iter().enumerate() {
        for change in 0..CHANGES {
            let seed = (index as u64) << 32 | change;
            let changed = changed(bytes, &mut Random(seed));
            match both(&changed, &|| format!("{name}, seed {seed}")) {
                Ok(_) => read += 1,
                Err(Unreadable::Malformed(why)) => {
                    refused += 1;
                    reasons.insert(format!("{why:?}").split('(').next().map(str::to_string));
                }
                Err(_) => refused += 1,
            }
        }
    }
    // The changes reach every check a reader makes but the limit on depth,
    // which `both_readers_stop_at_one_depth` does, and leave some plans that
    // still read.
    println!("{read} read, {refused} refused: {reasons:?}");
    assert!(read > 100 && refused > 1000, "{read} read, {refused} not");
    for reason in [
        "Truncated",
        "Trailing",
        "Overlong",
        "OutOfRange",
        "Unordered",
        "Invalid",
        "Custom",
    ] {
        assert!(
            reasons.contains(&Some(reason.to_string())),
            "no change was refused as {reason}: {reasons:?}"
        );
    }
}

#[test]
fn both_readers_stop_at_one_depth() {
    // A constant that holds itself, a marker at each level: what lies from
    // one marker to the next is one level's bytes, repeated here past what
    // the writer would write.
    let marker = "a type that marks its level";
    let nest = |inner| Constant::Variant {
        ty: marker.to_string(),
        ordinal: 0,
        name: "Held".to_string(),
        fields: vec![("inner".to_string(), inner)],
    };
    let (_, bytes) = plans().swap_remove(0);
    let mut plan = RuntimePlan::decode(&bytes).expect("the plan reads");
    plan.sites.constants.push(nest(nest(Constant::Unit)));
    let bytes = plan.encode().expect("two levels have a canonical form");
    let places: Vec<usize> = (0..bytes.len())
        .filter(|at| bytes[*at..].starts_with(marker.as_bytes()))
        .collect();
    let [first, second] = places[..] else {
        panic!("one marker a level: {places:?}");
    };
    let mut deepest = 0;
    for levels in 1..DEPTH as usize {
        let mut nested = bytes[..first].to_vec();
        for _ in 0..levels {
            nested.extend_from_slice(&bytes[first..second]);
        }
        nested.extend_from_slice(&bytes[second..]);
        match both(&nested, &|| format!("{levels} levels")) {
            Ok(_) => deepest = levels,
            Err(why) => assert_eq!(why, Unreadable::Malformed(Error::TooDeep)),
        }
    }
    // A level is an enum, its variant, a list and a pair, and the plan holds
    // the first a few levels down.
    assert!((60..64).contains(&deepest), "{deepest} levels read");
}

/// How many times each plan is changed.
const CHANGES: u64 = 300;
