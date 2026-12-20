//! Mutation fuzzing of the on-disk parsers (a bad file never stops the app): a deterministic, dependency-free stand-in for `cargo fuzz`
//! (which needs a nightly toolchain). Starts from valid files and corrupts them; the parsers must never panic, and
//! anything they accept must be internally consistent and survive a round trip.

use pw_core::bookmarks::Bookmarks;
use pw_core::session::{Session, TabState, WindowState};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(seed: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut data = seed.to_vec();
    for _ in 0..1 + rng.below(6) {
        if data.is_empty() {
            data.push(rng.next() as u8);
            continue;
        }
        let i = rng.below(data.len());
        match rng.below(7) {
            0 => data[i] ^= 1 << rng.below(8),
            1 => data[i] = rng.next() as u8,
            2 => data.truncate(i),
            3 => data.insert(i, rng.next() as u8),
            4 => {
                data.remove(i);
            }
            5 => {
                let j = rng.below(data.len());
                let chunk: Vec<u8> = data[i.min(j)..i.max(j)].to_vec();
                data.splice(i..i, chunk);
            }
            _ => {
                // Swap a structural character for another one.
                const TOKENS: &[u8] = b"{}[]\":,0-9\\null\xff\xc3";
                data[i] = TOKENS[rng.below(TOKENS.len())];
            }
        }
    }
    data
}

fn valid_session() -> Vec<u8> {
    Session::new(vec![
        WindowState {
            active: 1,
            tabs: vec![
                TabState {
                    url: "https://a.test/".into(),
                    title: "A \u{1f600}".into(),
                    owner: None,
                    pinned: false,
                    state: Some(vec![0, 1, 2, 255]),
                    ref_floor: Some(42),
                },
                TabState {
                    url: "https://b.test/?q=1".into(),
                    title: "B".into(),
                    owner: None,
                    pinned: false,
                    state: None,
                    ref_floor: None,
                },
            ],
        },
        WindowState {
            active: 0,
            tabs: vec![TabState {
                url: "about:blank".into(),
                title: String::new(),
                owner: None,
                pinned: false,
                state: None,
                ref_floor: None,
            }],
        },
    ])
    .to_json()
}

#[test]
fn session_parser_survives_mutation() {
    let seed = valid_session();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut accepted, mut rejected) = (0u32, 0u32);
    for _ in 0..200_000 {
        let input = mutate(&seed, &mut rng);
        match Session::from_json(&input) {
            Ok(s) => {
                accepted += 1;
                for w in &s.windows {
                    assert!(
                        !w.tabs.is_empty() && w.active < w.tabs.len(),
                        "invalid window accepted: {w:?}"
                    );
                }
                let again =
                    Session::from_json(&s.to_json()).expect("accepted sessions re-serialize");
                assert_eq!(again, s);
            }
            Err(_) => rejected += 1,
        }
    }
    // The corpus must exercise both outcomes, otherwise the fuzzer proves nothing.
    assert!(
        accepted > 100 && rejected > 100,
        "accepted {accepted}, rejected {rejected}"
    );
}

#[test]
fn bookmarks_parser_survives_mutation() {
    let mut b = Bookmarks::default();
    b.toggle("https://a.test/", "A");
    b.toggle("https://b.test/", "B \u{1f600}");
    let seed = b.to_json();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let (mut accepted, mut rejected) = (0u32, 0u32);
    for _ in 0..200_000 {
        match Bookmarks::from_json(&mutate(&seed, &mut rng)) {
            Ok(b) => {
                accepted += 1;
                let urls: Vec<_> = b.items().iter().map(|i| &i.url).collect();
                let mut dedup = urls.clone();
                dedup.sort();
                dedup.dedup();
                assert_eq!(dedup.len(), urls.len(), "duplicate bookmark accepted");
                assert!(b.items().iter().all(|i| !i.url.is_empty()));
                assert_eq!(
                    Bookmarks::from_json(&b.to_json()).unwrap().items(),
                    b.items()
                );
            }
            Err(_) => rejected += 1,
        }
    }
    assert!(
        accepted > 100 && rejected > 100,
        "accepted {accepted}, rejected {rejected}"
    );
}
