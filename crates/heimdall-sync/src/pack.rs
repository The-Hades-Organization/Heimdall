//! Makes a file smaller on the way: compressed, or as what changed since the
//! version that the other phone has.
//!
//! What comes from the other phone is only bounded here. Whoever unpacks a file
//! checks its digest before using it.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use sha2::{Digest, Sha256};

use crate::hex;

/// What a delta can point to: whole blocks of the old version.
pub const BLOCK: usize = 2048;

/// Of the content handled in memory for one parcel. What goes beyond travels as it is.
pub const MAX_WORKED: u64 = 32 * 1024 * 1024;

const WEAK: usize = 4;
/// Short, because a false match only costs sending the save again.
const STRONG: usize = 8;
/// How one block of the old version is described.
pub const MARK: usize = WEAK + STRONG;

/// On a real world of Terraria, the usual 6 is 5% smaller and takes three times as long.
const LEVEL: u32 = 4;

/// Blocks hashed for nothing before giving up on a delta, so that crafted marks
/// cannot keep this phone busy.
const MAX_MISSES: usize = 16 * 1024;

pub fn digest(content: &[u8]) -> String {
    hex::encode(&Sha256::digest(content))
}

pub fn compress(content: &[u8]) -> Vec<u8> {
    let mut packed = Packer::default();
    packed.put(content);
    packed.finish()
}

/// `None` unless it gives exactly `size` bytes. Never produces much more than that.
pub fn decompress(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut content = Vec::with_capacity(size);
    DeflateDecoder::new(packed)
        .take(size as u64 + 1)
        .read_to_end(&mut content)
        .ok()?;
    (content.len() == size).then_some(content)
}

/// Describes each whole block of the version that this phone has.
pub fn marks(base: &[u8]) -> Vec<u8> {
    let (blocks, _) = base.as_chunks::<BLOCK>();
    blocks
        .iter()
        .flat_map(|block| mark(Rolling::of(block).sum(), block))
        .collect()
}

fn mark(weak: u32, block: &[u8]) -> [u8; MARK] {
    let mut mark = [0; MARK];
    mark[..WEAK].copy_from_slice(&weak.to_be_bytes());
    mark[WEAK..].copy_from_slice(&Sha256::digest(block)[..STRONG]);
    mark
}

/// What turns the version described by `marks` into `new`. `None` if it is not
/// worth the effort.
pub fn delta(new: &[u8], marks: &[u8]) -> Option<Vec<u8>> {
    let (marks, _) = marks.as_chunks::<MARK>();
    let mut blocks = HashMap::with_capacity(marks.len());
    let mut weak = HashSet::with_capacity(marks.len());
    // Most positions match nothing, and this says so faster than the set.
    let mut is_possible = vec![false; 1 << 16];
    for (index, mark) in marks.iter().enumerate() {
        let [a, b, c, d, ..] = *mark;
        let sum = u32::from_be_bytes([a, b, c, d]);
        is_possible[slot(sum)] = true;
        weak.insert(sum);
        blocks.entry(*mark).or_insert(u32::try_from(index).ok()?);
    }

    let mut steps = Packer::default();
    let mut copy = Copy::default();
    let mut misses = 0;
    // Everything before `sent` is already in `steps` or in `copy`.
    let (mut sent, mut at) = (0, 0);
    let mut rolling = Rolling::of(new.first_chunk()?);
    while let Some(window) = new.get(at..at + BLOCK) {
        let sum = rolling.sum();
        let mut found = None;
        if is_possible[slot(sum)] && weak.contains(&sum) {
            found = blocks.get(&mark(sum, window)).copied();
            misses += usize::from(found.is_none());
            if misses > MAX_MISSES {
                return None;
            }
        }
        if let Some(index) = found {
            if sent == at && copy.count > 0 && copy.first + copy.count == index {
                copy.count += 1;
            } else {
                steps.step(copy, &new[sent..at])?;
                copy = Copy {
                    first: index,
                    count: 1,
                };
            }
            at += BLOCK;
            sent = at;
            match new[at..].first_chunk() {
                Some(next) => rolling = Rolling::of(next),
                None => break,
            }
        } else {
            if let Some(next) = new.get(at + BLOCK) {
                rolling.advance(new[at], *next);
            }
            at += 1;
        }
    }
    steps.step(copy, &new[sent..])?;
    Some(steps.finish())
}

/// `None` if `delta` points out of `base` or does not give exactly `size` bytes.
/// Never produces more than that.
pub fn apply(base: &[u8], delta: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut steps = DeflateDecoder::new(delta);
    let mut content = Vec::with_capacity(size);
    while content.len() < size {
        let mut number = || {
            let mut bytes = [0; 4];
            steps.read_exact(&mut bytes).ok()?;
            usize::try_from(u32::from_be_bytes(bytes)).ok()
        };
        // First block, number of blocks, and length of the new content after them.
        let (first, count, length) = (number()?, number()?, number()?);
        let start = first.checked_mul(BLOCK)?;
        let end = start.checked_add(count.checked_mul(BLOCK)?)?;
        let copied = base.get(start..end)?;
        // One that adds nothing could be repeated forever.
        let is_idle = copied.is_empty() && length == 0;
        if is_idle || copied.len().checked_add(length)? > size - content.len() {
            return None;
        }
        content.extend_from_slice(copied);
        let start = content.len();
        content.resize(start + length, 0);
        steps.read_exact(&mut content[start..]).ok()?;
    }
    let is_over = steps.read(&mut [0]).ok()? == 0;
    is_over.then_some(content)
}

/// Blocks of the old version, one after the other.
#[derive(Clone, Copy, Default)]
struct Copy {
    first: u32,
    count: u32,
}

struct Packer(DeflateEncoder<Vec<u8>>);

impl Default for Packer {
    fn default() -> Self {
        Self(DeflateEncoder::new(Vec::new(), Compression::new(LEVEL)))
    }
}

impl Packer {
    fn put(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).expect("memory takes every write");
    }

    fn step(&mut self, copy: Copy, new: &[u8]) -> Option<()> {
        if copy.count > 0 || !new.is_empty() {
            self.put(&copy.first.to_be_bytes());
            self.put(&copy.count.to_be_bytes());
            self.put(&u32::try_from(new.len()).ok()?.to_be_bytes());
            self.put(new);
        }
        Some(())
    }

    fn finish(self) -> Vec<u8> {
        self.0.finish().expect("memory takes every write")
    }
}

/// The checksum of rsync, which moves one byte ahead without reading the block again.
struct Rolling {
    a: u32,
    b: u32,
}

impl Rolling {
    fn of(block: &[u8; BLOCK]) -> Self {
        let (mut a, mut b) = (0_u32, 0_u32);
        for byte in block {
            a = a.wrapping_add(u32::from(*byte));
            b = b.wrapping_add(a);
        }
        Self { a, b }
    }

    fn advance(&mut self, out: u8, into: u8) {
        let out = u32::from(out);
        self.a = self.a.wrapping_sub(out).wrapping_add(u32::from(into));
        self.b = self
            .b
            .wrapping_sub(out.wrapping_mul(BLOCK as u32))
            .wrapping_add(self.a);
    }

    fn sum(&self) -> u32 {
        (self.a & 0xffff) | (self.b << 16)
    }
}

/// Both halves of the sum, so that similar blocks do not all fall together.
fn slot(sum: u32) -> usize {
    usize::from((sum ^ (sum >> 16)) as u16)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::tests::noise;

    /// A delta with any steps, true or not.
    pub fn steps(steps: &[(u32, u32, u32, &[u8])]) -> Vec<u8> {
        let mut packed = Packer::default();
        for (first, count, length, new) in steps {
            for number in [first, count, length] {
                packed.put(&number.to_be_bytes());
            }
            packed.put(new);
        }
        packed.finish()
    }

    #[test]
    fn only_what_changed_travels() {
        let old = noise(1, 60 * BLOCK + 100);
        let inserted = [&old[..30_000], b"new", &old[30_000..]].concat();
        let removed = [&old[..30_000], &old[30_500..]].concat();
        let moved = [&old[50_000..], &old[..50_000]].concat();
        let mut touched = old.clone();
        touched[70_000] = b'!';
        for new in [&old, &inserted, &removed, &moved, &touched] {
            let delta = delta(new, &marks(&old)).unwrap();
            assert!(delta.len() < 4 * BLOCK, "{}", delta.len());
            assert_eq!(apply(&old, &delta, new.len()).as_ref(), Some(new));
        }
    }

    #[test]
    fn any_size_comes_back_equal() {
        let old = noise(1, 3 * BLOCK);
        for size in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK, 5 * BLOCK + 7] {
            let new = noise(2, size);
            assert_eq!(decompress(&compress(&new), size), Some(new.clone()));
            for base in [&old[..], &new, &[]] {
                let delta = delta(&new, &marks(base));
                assert_eq!(delta.is_some(), size >= BLOCK);
                if let Some(delta) = delta {
                    assert_eq!(apply(base, &delta, size), Some(new.clone()));
                }
            }
        }
    }

    #[test]
    fn the_rolling_sum_matches_the_one_made_from_scratch() {
        let content = [noise(3, 3 * BLOCK), vec![255; BLOCK]].concat();
        let mut rolling = Rolling::of(content.first_chunk().unwrap());
        for at in 1..=content.len() - BLOCK {
            rolling.advance(content[at - 1], content[at - 1 + BLOCK]);
            let scratch = Rolling::of(content[at..].first_chunk().unwrap());
            assert_eq!(rolling.sum(), scratch.sum(), "at {at}");
        }
    }

    #[test]
    fn a_bomb_stops_at_the_announced_size() {
        let bomb = compress(&vec![0; 64 * 1024 * 1024]);
        assert!(bomb.len() < 100_000);
        assert_eq!(decompress(&bomb, 1000), None);
        assert_eq!(decompress(&bomb, 0), None);
        // As new content of a delta, and as copies of the same block.
        let zeros = vec![0; 1 << 20];
        let bomb = steps(&[(0, 0, 1 << 20, &zeros)]);
        assert_eq!(apply(&[], &bomb, 1000), None);
        let bomb = steps(&vec![(0, 1, 0, &[][..]); 100_000]);
        assert_eq!(apply(&[0; BLOCK], &bomb, 10 * BLOCK), None);
    }

    #[test]
    fn a_delta_only_reaches_the_blocks_there_are() {
        let base = noise(1, 2 * BLOCK + 10);
        let size = 2 * BLOCK;
        assert!(apply(&base, &steps(&[(0, 2, 0, b"")]), size).is_some());
        for bad in [
            (0, 3, 0),
            (1, 2, 0),
            (2, 1, 0),
            (u32::MAX, 1, 0),
            (1, u32::MAX, 0),
            (u32::MAX, u32::MAX, u32::MAX),
            // Adds nothing.
            (0, 0, 0),
            // Announces more than it brings.
            (0, 1, BLOCK as u32),
        ] {
            let (first, count, length) = bad;
            let delta = steps(&[(first, count, length, b"")]);
            assert_eq!(apply(&base, &delta, size), None, "{bad:?}");
        }
        // Too short, too long, and not even compressed.
        assert_eq!(apply(&base, &steps(&[(0, 1, 0, b"")]), size), None);
        assert_eq!(apply(&base, &steps(&[(0, 2, 0, b"more")]), size), None);
        assert_eq!(apply(&base, b"\xff\xff\xff", size), None);
        assert_eq!(decompress(b"\xff\xff\xff", size), None);
    }

    #[test]
    fn marks_made_to_waste_time_are_given_up_on() {
        // The sum of every window, with a wrong hash.
        let new = vec![0; 2 * MAX_MISSES];
        assert_eq!(delta(&new, &[0; MARK]), None);
    }

    /// On two versions of a real save, which stay out of the repository. Takes their
    /// paths from `HEIMDALL_OLD` and `HEIMDALL_NEW`.
    #[test]
    #[ignore = "needs two versions of a file"]
    fn measure() {
        fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
            let start = std::time::Instant::now();
            let result = work();
            println!("  {what}: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
            result
        }
        let read = |name| std::fs::read(std::env::var_os(name).unwrap()).unwrap();
        let (old, new) = (read("HEIMDALL_OLD"), read("HEIMDALL_NEW"));
        timed("digest", || digest(&new));
        let packed = timed("compress", || compress(&new));
        timed("decompress", || decompress(&packed, new.len())).unwrap();
        let marks = timed("marks", || marks(&old));
        let delta = timed("delta", || delta(&new, &marks));
        println!(
            "  whole {}, compressed {}, marks {}, delta {:?}",
            new.len(),
            packed.len(),
            marks.len(),
            delta.as_ref().map(Vec::len)
        );
        if let Some(delta) = delta {
            let made = timed("apply", || apply(&old, &delta, new.len()));
            assert!(made == Some(new));
        }
    }
}
