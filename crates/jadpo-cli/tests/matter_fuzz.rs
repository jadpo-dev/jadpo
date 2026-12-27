//! The properties the fuzz target `matter` holds the Matter controller and
//! the runtime to (docs/security.md, "Fuzzing"), over its seeds and the
//! same changes of them on every run: what a device sends is read, kept
//! and made an event of with no panic and within its limits. The target
//! itself, guided by coverage, runs in CI's `Fuzz` workflow.
//!
//! `JADPO_FUZZ_MESSAGES` says how many changed messages are tried, 4,000
//! when it isn't set.

#[path = "../../../fuzz/src/matter.rs"]
mod matter;

/// SplitMix64, so a run's messages are the same each time.
struct Drawn(u64);

impl Drawn {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % limit.max(1) as u64).expect("below a usize")
    }
}

/// `seed` with a few bytes changed, moved, repeated, cut or taken from
/// `other`, most of them past its mode.
fn changed(seed: &[u8], other: &[u8], drawn: &mut Drawn) -> Vec<u8> {
    let mut out = seed.to_vec();
    for _ in 0..=drawn.below(4) {
        let at = drawn.below(out.len());
        match drawn.below(7) {
            0 => out[at] ^= 1 << drawn.below(8),
            1 => out[at] = u8::try_from(drawn.below(256)).expect("a byte"),
            // The numbers most likely to be a limit.
            2 => out[at] = [0, 1, 0x7F, 0x80, 0xFE, 0xFF][drawn.below(6)],
            3 => out.truncate(at.max(1)),
            4 => {
                let to = (at + drawn.below(64)).min(out.len());
                let again = out[at..to].to_vec();
                out.splice(at..at, again);
            }
            5 => {
                let to = (at + drawn.below(16)).min(out.len());
                out.drain(at..to);
                if out.is_empty() {
                    out.push(0);
                }
            }
            _ => {
                let from = drawn.below(other.len());
                let to = (from + drawn.below(128)).min(other.len());
                out.splice(at..at, other[from..to].iter().copied());
            }
        }
    }
    out
}

#[test]
fn whatever_a_device_sends_is_read_and_kept_within_its_limits() {
    let seeds = matter::seeds();
    assert!(seeds.len() > 20, "{}", seeds.len());
    for seed in &seeds {
        matter::run(seed);
    }
    let messages: usize = std::env::var("JADPO_FUZZ_MESSAGES")
        .ok()
        .map_or(4_000, |text| {
            text.parse().expect("JADPO_FUZZ_MESSAGES is a number")
        });
    let mut drawn = Drawn(1);
    for _ in 0..messages {
        let seed = &seeds[drawn.below(seeds.len())];
        let other = &seeds[drawn.below(seeds.len())];
        let input = changed(seed, other, &mut drawn);
        if std::panic::catch_unwind(|| matter::run(&input)).is_err() {
            let hex: String = input.iter().map(|byte| format!("{byte:02x}")).collect();
            panic!("a message broke a guarantee: {hex}");
        }
    }
}
