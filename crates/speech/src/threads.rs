// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How many threads a speech model reads with.

/// More than this gains little, and heats a laptop.
const MOST: usize = 4;

/// As many as there are real cores, 4 at most. Two threads on one core share what the models need most, so on a laptop
/// with two cores and four threads, four would be slower than two.
pub fn threads() -> i32 {
    static THREADS: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *THREADS.get_or_init(|| i32::try_from(cores().clamp(1, MOST)).unwrap_or(1))
}

/// Real cores, or what runs at once where that can't be told.
#[cfg(windows)]
fn cores() -> usize {
    let otherwise = std::thread::available_parallelism().map_or(MOST, usize::from);
    let mut size = 0;
    // SAFETY: the first call only says how much room the answer takes; the second is given that much, in whole words
    let found = unsafe {
        GetLogicalProcessorInformationEx(CORES, std::ptr::null_mut(), &mut size);
        let mut room = vec![0_u64; (size as usize).div_ceil(8)];
        (GetLogicalProcessorInformationEx(CORES, room.as_mut_ptr().cast(), &mut size) != 0).then_some(room)
    };
    let Some(room) = found else { return otherwise };
    // one entry for each core: what it is, then its own length, four bytes each
    let bytes: Vec<u8> = room.iter().flat_map(|word| word.to_ne_bytes()).take(size as usize).collect();
    let (mut at, mut cores) = (0, 0);
    while let Some(length) = bytes.get(at + 4..at + 8).and_then(|b| b.try_into().ok()).map(u32::from_ne_bytes) {
        if length == 0 {
            break;
        }
        cores += 1;
        at += length as usize;
    }
    if cores == 0 { otherwise } else { cores }
}

#[cfg(windows)]
const CORES: i32 = 0;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalProcessorInformationEx(which: i32, room: *mut u8, size: *mut u32) -> i32;
}

/// The Mac's always have four fast ones.
#[cfg(not(windows))]
fn cores() -> usize {
    std::thread::available_parallelism().map_or(MOST, usize::from)
}

#[cfg(test)]
mod tests {
    #[test]
    fn at_least_one_and_no_more_than_run_at_once() {
        let most = std::thread::available_parallelism().map_or(4, usize::from) as i32;
        assert!((1..=most.min(4)).contains(&super::threads()), "{} of {most}", super::threads());
    }
}
