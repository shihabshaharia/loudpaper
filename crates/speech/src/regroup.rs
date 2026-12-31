// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/voices/cluster.ts and floor.ts. Copyright (c) 2026 Frigade, MIT
// (licenses/yogurt-MIT.txt). Their tests are ported from app/test/voices.test.ts.

//! After a meeting, its voices told apart again with everything heard, without being told how many there are.
//!
//! Spectral clustering on a pruned cosine-affinity graph, the count from the largest eigengap of its Laplacian, tried
//! at several pruning levels and the best-separated kept (NME-SC, Park et al. 2019). On a 57-minute Teams call with six
//! remote speakers, Yogurt found six. Then groups whose average voices are this alike are one person: on that call two
//! different people never came out above 0.50, while two halves of one person's speech never came out below 0.84.
//! This keeps a lone remote person one speaker (the eigengap always offers at least two).
//!
//! Live, each sentence joins the voice it's most like as it comes (`voice_core::voices`); this pass can undo an early
//! wrong turn.

use nalgebra::{DMatrix, SymmetricEigen};

const SAME_PERSON: f64 = 0.7;
const PRUNING: [f64; 7] = [0.02, 0.04, 0.06, 0.08, 0.1, 0.15, 0.2];
const K_MAX: usize = 10;
/// Past this many sentences the graph is built on an even sample (the eigensolver grows with the cube); the rest join
/// by nearest centre.
const MAX_POINTS: usize = 800;
const KMEANS_STARTS: usize = 10;
/// A voice is someone only with this much speech, over at least this many lines: less is noise, a cough, or a line
/// with two people in it.
pub const VOICE_MIN_MS: u64 = 8_000;
const VOICE_MIN_LINES: usize = 2;
/// Lines this long or longer carry a clear enough voice to build the groups from; shorter ones join the nearest.
const ANCHOR_MS: u64 = 2_000;

/// A voice whose lines are on average less like their own average than this is more than one person. On a Meet call
/// with 6–7 people, three who each spoke for 15–25 s came out as one voice at 0.46; voices that were one person sat at
/// 0.64–0.73, on that call and on calls with one person on the other side.
const LOOSE: f64 = 0.55;
/// Parts of a loose voice this alike are one person again: in that catch-all voice, parts that were plainly different
/// people came out at 0.28–0.41 and parts of one person at 0.66–0.72.
const SAME_PART: f64 = 0.6;

/// Each loose voice clustered again on its own lines, its parts that sound alike joined back up. The whole meeting's
/// clustering takes its count from the largest gap, which the few people who talk the most decide: the ones who say
/// little end up together.
fn split_loose(prints: &[Vec<f32>], anchors: &[usize], labels: Vec<usize>) -> Vec<usize> {
    let direction = |i: usize| unit(&prints[i].iter().map(|x| f64::from(*x)).collect::<Vec<_>>());
    let count = labels.iter().max().map_or(0, |m| m + 1);
    let mut out = labels.clone();
    let mut next = count;
    for voice in 0..count {
        let own: Vec<usize> = (0..prints.len()).filter(|&i| labels[i] == voice).collect();
        if own.len() < 8 {
            continue;
        }
        let dirs: Vec<Vec<f64>> = own.iter().map(|&i| direction(i)).collect();
        let centre = unit(&mean(&dirs, dirs[0].len()));
        let tight = dirs.iter().map(|d| dot(d, &centre)).sum::<f64>() / dirs.len() as f64;
        if tight >= LOOSE {
            continue;
        }
        let own_prints: Vec<Vec<f32>> = own.iter().map(|&i| prints[i].clone()).collect();
        let own_anchors: Vec<usize> =
            own.iter().enumerate().filter(|(_, i)| anchors.contains(i)).map(|(j, _)| j).collect();
        let (parts, sub) = cluster_voices(&own_prints, Some(&own_anchors));
        if parts < 2 {
            continue;
        }
        // parts that sound alike are one person: each part joins the first earlier part it's like
        let part_centre = |k: usize| {
            let rows: Vec<&Vec<f64>> = dirs.iter().zip(&sub).filter(|(_, s)| **s == k).map(|(d, _)| d).collect();
            unit(&mean(rows, dirs[0].len()))
        };
        let centres: Vec<Vec<f64>> = (0..parts).map(part_centre).collect();
        let mut join: Vec<usize> = (0..parts).collect();
        for b in 1..parts {
            if let Some(a) = (0..b).find(|&a| join[a] == a && dot(&centres[a], &centres[b]) > SAME_PART) {
                join[b] = a;
            }
        }
        // the first part keeps the voice's number, the others are new voices
        let mut number: Vec<Option<usize>> = vec![None; parts];
        for (j, &i) in own.iter().enumerate() {
            let root = join[sub[j]];
            out[i] = *number[root].get_or_insert_with(|| {
                if root == join[0] {
                    voice
                } else {
                    next += 1;
                    next - 1
                }
            });
        }
    }
    if next == count {
        return out;
    }
    // a part split off may be a voice heard elsewhere, its shorter lines: the same as the whole meeting's groups
    let centre = |v: usize| {
        let rows: Vec<Vec<f64>> = (0..prints.len()).filter(|&i| out[i] == v).map(direction).collect();
        unit(&mean(&rows, rows[0].len()))
    };
    let centres: Vec<Vec<f64>> = (0..next).map(centre).collect();
    let mut join: Vec<usize> = (0..next).collect();
    for b in 1..next {
        if let Some(a) = (0..b).find(|&a| join[a] == a && dot(&centres[a], &centres[b]) > SAME_PERSON) {
            join[b] = a;
        }
    }
    out.iter().map(|&v| join[v]).collect()
}

/// A meeting's lines told apart by voice, from each line's voiceprint and length: each line's voice (0 the one heard
/// most) and how many voices there are.
pub fn regroup(lines: &[(&[f32], u64)]) -> (Vec<usize>, usize) {
    let prints: Vec<Vec<f32>> = lines.iter().map(|(print, _)| print.to_vec()).collect();
    let anchors: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].1 >= ANCHOR_MS).collect();
    let (_, labels) = cluster_voices(&prints, Some(&anchors));
    let labels = split_loose(&prints, &anchors, labels);
    let spoken: Vec<Spoken> =
        labels.iter().zip(lines).map(|(&voice, (print, ms))| Spoken { voice, ms: *ms, print }).collect();
    fold_small(&spoken)
}

/// A long line's voiceprint is taken in pieces about this long too: two people can follow each other inside one line,
/// and its one print is then like neither. On a Meet call with 6–7 people, whole lines' prints came out as 5 voices
/// and one of them a mix; 3-second pieces' as 6 voices, none a mix.
pub const PIECE_MS: u64 = 3_000;

/// The pieces of a line of `len` samples, at `per_ms` samples a millisecond, to take a voiceprint of each: the whole
/// line when it's shorter than two pieces, and a short last piece joins the one before.
pub fn pieces(len: usize, per_ms: usize) -> Vec<std::ops::Range<usize>> {
    let piece = PIECE_MS as usize * per_ms;
    if piece == 0 || len <= piece * 2 {
        return std::iter::once(0..len).collect();
    }
    let mut cut: Vec<std::ops::Range<usize>> = (0..len).step_by(piece).map(|s| s..(s + piece).min(len)).collect();
    if let Some(last) = cut.pop_if(|last| last.len() < piece / 2) {
        cut.last_mut().expect("two or more").end = last.end;
    }
    cut
}

/// As [`regroup`], for lines with a voiceprint for each of their pieces (and how long each piece is): each line's voice
/// is the one most of its time went to.
pub fn regroup_lines(lines: &[Vec<(&[f32], u64)>]) -> (Vec<usize>, usize) {
    let flat: Vec<(&[f32], u64)> = lines.iter().flatten().copied().collect();
    let (voices, count) = regroup(&flat);
    let mut at = 0;
    let picked: Vec<usize> = lines
        .iter()
        .map(|pieces| {
            let mut time = vec![0u64; count.max(1)];
            for (_, ms) in pieces {
                time[voices[at]] += ms;
                at += 1;
            }
            (0..time.len()).max_by_key(|&v| (time[v], std::cmp::Reverse(v))).unwrap_or(0)
        })
        .collect();
    // numbered again, 0 the voice with the most time, as a voice can lose all its lines to the others
    let mut time: Vec<(usize, u64)> = Vec::new();
    for (voice, pieces) in picked.iter().zip(lines) {
        let ms: u64 = pieces.iter().map(|(_, ms)| ms).sum();
        match time.iter_mut().find(|(v, _)| v == voice) {
            Some((_, total)) => *total += ms,
            None => time.push((*voice, ms)),
        }
    }
    time.sort_by_key(|&(voice, ms)| (std::cmp::Reverse(ms), voice));
    let rank = |voice: usize| time.iter().position(|(v, _)| *v == voice).expect("a voice with time");
    (picked.iter().map(|&v| rank(v)).collect(), time.len())
}

/// Lines told apart as they came, each with its voice, voiceprint and length, without the voices that only ever said
/// something short: a "haa" or an "okay" is too little to tell a person by, and came out as someone new each time. They
/// join the voice they're most like of those with a longer line. The voices are numbered from 0 in the order first
/// heard. For while a meeting goes on; `regroup` is for once it's over.
pub fn join_short(lines: &[(usize, &[f32], u64)]) -> Vec<usize> {
    let direction = |print: &[f32]| unit(&print.iter().map(|x| f64::from(*x)).collect::<Vec<_>>());
    let mut clear: Vec<(usize, Vec<f64>)> = Vec::new();
    for (voice, ..) in lines.iter().filter(|(.., ms)| *ms >= ANCHOR_MS) {
        if !clear.iter().any(|(known, _)| known == voice) {
            let own: Vec<Vec<f64>> =
                lines.iter().filter(|(v, ..)| v == voice).map(|(_, print, _)| direction(print)).collect();
            clear.push((*voice, unit(&mean(&own, own[0].len()))));
        }
    }
    let nearest = |print: &[f32]| {
        let print = direction(print);
        clear.iter().max_by(|a, b| dot(&a.1, &print).total_cmp(&dot(&b.1, &print))).map_or(0, |(voice, _)| *voice)
    };
    let mut order: Vec<usize> = Vec::new();
    let joined = lines.iter().map(|(voice, print, _)| {
        let voice = if clear.iter().any(|(known, _)| known == voice) { *voice } else { nearest(print) };
        order.iter().position(|known| *known == voice).unwrap_or_else(|| {
            order.push(voice);
            order.len() - 1
        })
    });
    joined.collect()
}

fn unit(v: &[f64]) -> Vec<f64> {
    let n = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let n = if n == 0.0 { 1.0 } else { n };
    v.iter().map(|x| x / n).collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn mean<'a>(rows: impl IntoIterator<Item = &'a Vec<f64>>, dim: usize) -> Vec<f64> {
    let rows: Vec<&Vec<f64>> = rows.into_iter().collect();
    let mut m = vec![0.0; dim];
    for row in &rows {
        for (m, x) in m.iter_mut().zip(row.iter()) {
            *m += x / rows.len() as f64;
        }
    }
    m
}

/// A small seeded generator, so the same meeting always comes out the same.
struct Random(u32);
impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0) / 4_294_967_296.0
    }
}

/// k-means with k-means++ starts, the best of several: the labels.
fn kmeans(points: &[Vec<f64>], k: usize, starts: usize, seed: u32) -> Vec<usize> {
    let n = points.len();
    if k >= n {
        return (0..n).collect();
    }
    let mut rnd = Random(seed);
    let dist = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>();
    let mut best: Option<(Vec<usize>, f64)> = None;
    for _ in 0..starts {
        let mut centres = vec![points[(rnd.next() * n as f64) as usize].clone()];
        while centres.len() < k {
            let d: Vec<f64> =
                points.iter().map(|p| centres.iter().map(|c| dist(p, c)).fold(f64::INFINITY, f64::min)).collect();
            let mut r = rnd.next() * d.iter().sum::<f64>();
            let mut i = 0;
            while i < n - 1 && {
                r -= d[i];
                r > 0.0
            } {
                i += 1;
            }
            centres.push(points[i].clone());
        }
        let mut labels = vec![usize::MAX; n];
        for _ in 0..100 {
            let next: Vec<usize> = points
                .iter()
                .map(|p| {
                    let (mut b, mut bd) = (0, f64::INFINITY);
                    for (j, c) in centres.iter().enumerate() {
                        let x = dist(p, c);
                        if x < bd {
                            (b, bd) = (j, x);
                        }
                    }
                    b
                })
                .collect();
            let moved = next != labels;
            labels = next;
            for (j, centre) in centres.iter_mut().enumerate() {
                let mine: Vec<&Vec<f64>> =
                    points.iter().zip(&labels).filter(|(_, l)| **l == j).map(|(p, _)| p).collect();
                if !mine.is_empty() {
                    *centre = mean(mine, points[0].len());
                }
            }
            if !moved {
                break;
            }
        }
        let cost: f64 = points.iter().zip(&labels).map(|(p, l)| dist(p, &centres[*l])).sum();
        if best.as_ref().is_none_or(|(_, c)| cost < *c) {
            best = Some((labels, cost));
        }
    }
    best.map(|(labels, _)| labels).unwrap_or_default()
}

struct Level {
    k: usize,
    ratio: f64,
    labels: Vec<usize>,
}

/// One pruning level: the count from the eigengap, how well it separates (smaller is better), and the labels.
fn spectral(affinity: &[Vec<f64>], p: f64) -> Level {
    let n = affinity.len();
    let keep = ((p * n as f64).floor() as usize).max(2);
    // each row keeps only its strongest links, then made symmetric
    let pruned: Vec<Vec<f64>> = affinity
        .iter()
        .map(|row| {
            let mut sorted = row.clone();
            sorted.sort_by(|a, b| b.total_cmp(a));
            let cut = sorted[keep.min(n) - 1];
            row.iter().map(|&v| if v >= cut { v } else { 0.0 }).collect()
        })
        .collect();
    let sym = DMatrix::from_fn(n, n, |i, j| (pruned[i][j] + pruned[j][i]) / 2.0);
    let d: Vec<f64> = (0..n).map(|i| 1.0 / (sym.row(i).sum() + 1e-9).sqrt()).collect();
    let laplacian = DMatrix::from_fn(n, n, |i, j| f64::from(u8::from(i == j)) - d[i] * sym[(i, j)] * d[j]);
    let eig = SymmetricEigen::new(laplacian);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| eig.eigenvalues[a].total_cmp(&eig.eigenvalues[b]));
    let vals: Vec<f64> = order.iter().map(|&i| eig.eigenvalues[i]).collect();
    let kmax = K_MAX.min(n - 1);
    let gaps: Vec<f64> = (0..kmax).map(|i| vals[i + 1] - vals[i]).collect();
    // at least two: the gap after the first eigenvalue only says the graph is connected
    let mut k = 2;
    for i in 2..=kmax {
        if gaps[i - 1] > gaps[k - 1] {
            k = i;
        }
    }
    let ratio = p / (gaps[k - 1] + 1e-9);
    let rows: Vec<Vec<f64>> =
        (0..n).map(|r| unit(&order[..k].iter().map(|&c| eig.eigenvectors[(r, c)]).collect::<Vec<_>>())).collect();
    Level { k, ratio, labels: kmeans(&rows, k, KMEANS_STARTS, 1) }
}

/// A speaker for each voiceprint (0 the one heard most), and how many speakers. `anchors`: the voiceprints to build
/// the groups from; the others take the nearest group. All of them when None.
pub fn cluster_voices(prints: &[Vec<f32>], anchors: Option<&[usize]>) -> (usize, Vec<usize>) {
    let n = prints.len();
    if n == 0 {
        return (0, Vec::new());
    }
    let dim = prints[0].len();
    let raw: Vec<Vec<f64>> =
        prints.iter().map(|p| unit(&p.iter().map(|&x| f64::from(x)).collect::<Vec<_>>())).collect();
    // centred: what every sentence shares (the call's codec, the room) is taken off, leaving the voice
    let centre = mean(&raw, dim);
    let x: Vec<Vec<f64>> =
        raw.iter().map(|v| unit(&v.iter().zip(&centre).map(|(a, c)| a - c).collect::<Vec<_>>())).collect();
    let mut used: Vec<usize> = match anchors {
        Some(anchors) if anchors.len() >= 10 => anchors.to_vec(),
        _ => (0..n).collect(),
    };
    if used.len() > MAX_POINTS {
        let step = used.len() as f64 / MAX_POINTS as f64;
        used = (0..MAX_POINTS).map(|i| used[(i as f64 * step) as usize]).collect();
    }
    if used.len() < 4 {
        return (1, vec![0; n]);
    }
    let points: Vec<&Vec<f64>> = used.iter().map(|&i| &x[i]).collect();
    let affinity: Vec<Vec<f64>> = points.iter().map(|a| points.iter().map(|b| dot(a, b).max(0.0)).collect()).collect();
    let levels = PRUNING.map(|p| spectral(&affinity, p));
    let best = levels.iter().reduce(|a, b| if b.ratio < a.ratio { b } else { a }).expect("seven levels");

    // every voiceprint joins the nearest group centre
    let centres: Vec<Vec<f64>> = (0..best.k)
        .map(|c| unit(&mean(used.iter().zip(&best.labels).filter(|(_, l)| **l == c).map(|(i, _)| &x[*i]), dim)))
        .collect();
    let mut labels: Vec<usize> = x
        .iter()
        .map(|v| {
            let mut b = 0;
            for (j, c) in centres.iter().enumerate() {
                if dot(v, c) > dot(v, &centres[b]) {
                    b = j;
                }
            }
            b
        })
        .collect();

    // groups that are the same voice become one (raw voiceprints: centring would make a lone voice look like noise)
    let mut groups: Vec<usize> = Vec::new();
    for &l in &labels {
        if !groups.contains(&l) {
            groups.push(l);
        }
    }
    let raw_centre = |g: usize| unit(&mean(raw.iter().zip(&labels).filter(|(_, l)| **l == g).map(|(r, _)| r), dim));
    let centres: Vec<Vec<f64>> = groups.iter().map(|&g| raw_centre(g)).collect();
    let mut parent: Vec<usize> = groups.clone();
    let root = |parent: &[usize], g: usize| {
        let mut at = groups.iter().position(|&x| x == g).expect("a group");
        while parent[at] != groups[at] {
            at = groups.iter().position(|&x| x == parent[at]).expect("a group");
        }
        groups[at]
    };
    for a in 0..groups.len() {
        for b in a + 1..groups.len() {
            if dot(&centres[a], &centres[b]) > SAME_PERSON {
                let (ra, rb) = (root(&parent, groups[a]), root(&parent, groups[b]));
                let at = groups.iter().position(|&x| x == rb).expect("a group");
                parent[at] = ra;
            }
        }
    }
    labels = labels.iter().map(|&l| root(&parent, l)).collect();

    // 0 for the one heard most, then 1, 2...
    let mut size: Vec<(usize, usize)> = Vec::new();
    for &l in &labels {
        match size.iter_mut().find(|(g, _)| *g == l) {
            Some((_, n)) => *n += 1,
            None => size.push((l, 1)),
        }
    }
    size.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let rank = |l: usize| size.iter().position(|(g, _)| *g == l).expect("a group");
    (size.len(), labels.iter().map(|&l| rank(l)).collect())
}

/// One line for [`fold_small`]: its voice, how long it is, and its voiceprint.
pub struct Spoken<'a> {
    pub voice: usize,
    pub ms: u64,
    pub print: &'a [f32],
}

/// The grouping always offers at least two voices and splits further on little audio: two lines once came out as five
/// speakers. A wrong extra speaker is worse than one too few, so a voice with a few seconds or a single line is put
/// with the nearest voice that has enough; with none that has, everything is one voice. Each line's voice (0 the one
/// heard most), and how many there are.
pub fn fold_small(lines: &[Spoken]) -> (Vec<usize>, usize) {
    if lines.is_empty() {
        return (Vec::new(), 0);
    }
    struct Heard {
        voice: usize,
        ms: u64,
        lines: usize,
        sum: Vec<f64>,
    }
    let mut heard: Vec<Heard> = Vec::new();
    for line in lines {
        let print = unit(&line.print.iter().map(|&x| f64::from(x)).collect::<Vec<_>>());
        let at = match heard.iter().position(|h| h.voice == line.voice) {
            Some(at) => at,
            None => {
                heard.push(Heard { voice: line.voice, ms: 0, lines: 0, sum: vec![0.0; print.len()] });
                heard.len() - 1
            }
        };
        let h = &mut heard[at];
        h.ms += line.ms;
        h.lines += 1;
        for (s, x) in h.sum.iter_mut().zip(&print) {
            *s += x;
        }
    }
    let mut real: Vec<&Heard> = heard.iter().filter(|h| h.ms >= VOICE_MIN_MS && h.lines >= VOICE_MIN_LINES).collect();
    if real.is_empty() {
        return (vec![0; lines.len()], 1);
    }
    real.sort_by_key(|h| std::cmp::Reverse(h.ms));
    let centres: Vec<Vec<f64>> = real.iter().map(|h| unit(&h.sum)).collect();
    let voices = lines
        .iter()
        .map(|line| {
            if let Some(at) = real.iter().position(|h| h.voice == line.voice) {
                return at;
            }
            let print = unit(&line.print.iter().map(|&x| f64::from(x)).collect::<Vec<_>>());
            let mut best = 0;
            for (i, c) in centres.iter().enumerate() {
                if dot(&print, c) > dot(&print, &centres[best]) {
                    best = i;
                }
            }
            best
        })
        .collect();
    (voices, real.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A seeded stand-in for a voice: voiceprints scattered around a direction of its own.
    fn voices(sizes: &[usize]) -> (Vec<Vec<f32>>, Vec<usize>) {
        let (spread, dim) = (0.35, 64);
        let mut s = Random(7);
        let mut rnd = || s.next() - 0.5;
        let centres: Vec<Vec<f64>> = sizes.iter().map(|_| (0..dim).map(|_| rnd()).collect()).collect();
        let (mut prints, mut truth) = (Vec::new(), Vec::new());
        for (v, &n) in sizes.iter().enumerate() {
            for _ in 0..n {
                prints.push(centres[v].iter().map(|c| (c + rnd() * spread) as f32).collect());
                truth.push(v);
            }
        }
        (prints, truth)
    }

    /// The same grouping, whatever numbers the groups got.
    fn same_groups(a: &[usize], b: &[usize]) -> bool {
        (0..a.len()).all(|i| (0..a.len()).all(|j| (a[i] == a[j]) == (b[i] == b[j])))
    }

    #[test]
    fn finds_how_many_voices_there_are_without_being_told_and_who_is_who() {
        for sizes in [&[80, 60][..], &[90, 70, 50], &[60, 60, 50, 40, 30]] {
            let (prints, truth) = voices(sizes);
            let (count, labels) = cluster_voices(&prints, None);
            assert_eq!(count, sizes.len(), "{sizes:?}");
            assert!(same_groups(&labels, &truth), "{sizes:?}");
        }
    }

    #[test]
    fn keeps_one_voice_one_speaker() {
        let (prints, _) = voices(&[150]);
        assert_eq!(cluster_voices(&prints, None).0, 1);
    }

    #[test]
    fn numbers_the_voices_by_how_much_they_are_heard() {
        let (prints, truth) = voices(&[30, 120, 60]);
        let (_, labels) = cluster_voices(&prints, None);
        let first = |v: usize| truth.iter().position(|&t| t == v).unwrap();
        assert_eq!((labels[first(1)], labels[first(2)], labels[first(0)]), (0, 1, 2));
    }

    #[test]
    fn builds_the_groups_from_the_anchors_and_puts_the_rest_with_the_nearest() {
        let (prints, truth) = voices(&[70, 70]);
        let anchors: Vec<usize> = (0..prints.len()).filter(|i| i % 3 != 0).collect();
        assert!(same_groups(&cluster_voices(&prints, Some(&anchors)).1, &truth));
    }

    #[test]
    fn comes_out_the_same_each_time() {
        let (prints, _) = voices(&[50, 40, 30]);
        assert_eq!(cluster_voices(&prints, None), cluster_voices(&prints, None));
    }

    #[test]
    fn handles_nothing_and_almost_nothing() {
        assert_eq!(cluster_voices(&[], None), (0, Vec::new()));
        assert_eq!(cluster_voices(&[vec![1.0, 0.0], vec![0.9, 0.1]], None).0, 1);
    }

    #[test]
    fn kmeans_splits_plainly_separate_points() {
        let labels = kmeans(&[vec![0.0, 0.0], vec![0.0, 1.0], vec![10.0, 10.0], vec![10.0, 11.0]], 2, KMEANS_STARTS, 1);
        assert_eq!(labels[0], labels[1]);
        assert_eq!(labels[2], labels[3]);
        assert_ne!(labels[0], labels[2]);
    }

    #[test]
    fn a_meetings_lines_are_regrouped_by_voice_short_lines_joining_the_nearest() {
        let (prints, truth) = voices(&[40, 30, 20]);
        // every fourth line is a short one, too short to build the groups from
        let lines: Vec<(&[f32], u64)> =
            prints.iter().enumerate().map(|(i, p)| (&p[..], if i % 4 == 0 { 900 } else { 4_000 })).collect();
        let (voices, count) = regroup(&lines);
        assert_eq!(count, 3);
        assert!(same_groups(&voices, &truth));
        assert_eq!(voices[0], 0, "the one heard most is the first voice");
    }

    #[test]
    fn a_voice_that_is_several_people_is_split_and_one_that_is_one_kept() {
        // the whole meeting's grouping took the four who said little for one
        let (prints, truth) = voices(&[60, 50, 12, 12, 12, 12]);
        let lumped: Vec<usize> = truth.iter().map(|&t| t.min(2)).collect();
        let anchors: Vec<usize> = (0..prints.len()).collect();
        assert!(same_groups(&split_loose(&prints, &anchors, lumped.clone()), &truth));
        // one person's voice stays as it is
        let one: Vec<usize> = truth.iter().filter(|&&t| t < 2).copied().collect();
        assert_eq!(split_loose(&prints[..one.len()], &anchors[..one.len()], one.clone()), one);
    }

    #[test]
    fn a_long_line_is_cut_in_pieces_and_takes_the_voice_most_of_it_had() {
        assert_eq!(pieces(5_000 * 16, 16), vec![0..80_000], "shorter than two pieces");
        assert_eq!(pieces(7_000 * 16, 16), vec![0..48_000, 48_000..112_000], "a short last piece joins");
        assert_eq!(pieces(8_000 * 16, 16), vec![0..48_000, 48_000..96_000, 96_000..128_000]);
        let (prints, truth) = voices(&[40, 30]);
        let one = |i: usize| (&prints[i][..], 3_000);
        let first = truth.iter().position(|&t| t == truth[0]).expect("a first");
        let other = truth.iter().position(|&t| t != truth[0]).expect("another");
        let mut lines: Vec<Vec<(&[f32], u64)>> = (0..prints.len()).map(|i| vec![one(i)]).collect();
        // one line mostly the first voice, with a little of the other
        lines.push(vec![one(first), one(first), (&prints[other][..], 1_000)]);
        let (found, count) = regroup_lines(&lines);
        assert_eq!(count, 2);
        assert_eq!(found[prints.len()], found[first]);
    }

    #[test]
    fn one_person_on_the_other_side_stays_one_voice() {
        let (prints, _) = voices(&[25]);
        let lines: Vec<(&[f32], u64)> = prints.iter().map(|p| (&p[..], 3_000)).collect();
        assert_eq!(regroup(&lines), (vec![0; 25], 1));
    }

    #[test]
    #[ignore = "a timing, run with --release --nocapture"]
    fn regrouping_a_long_meeting_takes() {
        let (prints, _) = voices(&[300, 250, 150, 100]);
        let lines: Vec<(&[f32], u64)> = prints.iter().map(|p| (&p[..], 3_000)).collect();
        let started = std::time::Instant::now();
        let (_, count) = regroup(&lines);
        eprintln!("{} lines, {count} voices, in {:?}", lines.len(), started.elapsed());
    }

    fn spoken(voice: usize, ms: u64, print: &[f32]) -> Spoken<'_> {
        Spoken { voice, ms, print }
    }

    #[test]
    fn someone_who_only_said_something_short_so_far_isnt_one_more_person() {
        let (a, b): (&[f32], &[f32]) = (&[1.0, 0.0, 0.0], &[0.0, 1.0, 0.0]);
        // a "haa" and an "okay" of the first person's, heard as two others
        let haa: &[f32] = &[0.5, 0.2, 0.8];
        let okay: &[f32] = &[0.4, 0.3, -0.8];
        let lines = [(0, a, 3_000), (1, haa, 700), (0, a, 900), (2, okay, 1_300), (0, a, 2_500)];
        assert_eq!(join_short(&lines), [0, 0, 0, 0, 0]);
        // a second person who said a whole sentence is one, with no number left out for the short ones
        let lines = [(0, a, 3_000), (1, haa, 700), (3, b, 2_000), (3, b, 600)];
        assert_eq!(join_short(&lines), [0, 0, 1, 1]);
        assert_eq!(join_short(&[(0, a, 700), (1, b, 700)]), [0, 0], "nothing to tell anyone by yet");
        assert_eq!(join_short(&[]), [0; 0]);
    }

    #[test]
    fn two_lines_are_never_five_speakers() {
        assert_eq!(fold_small(&[spoken(0, 6_000, &[1.0, 0.0]), spoken(3, 5_000, &[0.0, 1.0])]), (vec![0, 0], 1));
        assert_eq!(fold_small(&[]), (Vec::new(), 0));
    }

    #[test]
    fn a_voice_with_a_few_seconds_or_a_single_line_goes_to_the_nearest_that_has_enough() {
        let lines = [
            spoken(0, 6_000, &[1.0, 0.0]),
            spoken(0, 6_000, &[1.0, 0.1]),
            spoken(1, 5_000, &[0.0, 1.0]),
            spoken(1, 5_000, &[0.1, 1.0]),
            spoken(2, 3_000, &[0.9, 0.3]),
            spoken(3, 20_000, &[0.2, 1.0]),
        ];
        // voice 2 (3 s) is nearest voice 0; voice 3 is long but one line, nearest voice 1
        assert_eq!(fold_small(&lines), (vec![0, 0, 1, 1, 0, 1], 2));
    }

    #[test]
    fn voices_that_have_enough_are_kept_the_one_heard_most_first() {
        let lines = [
            spoken(5, 4_000, &[1.0, 0.0]),
            spoken(5, 4_000, &[1.0, 0.0]),
            spoken(7, 9_000, &[0.0, 1.0]),
            spoken(7, 9_000, &[0.0, 1.0]),
        ];
        assert_eq!(fold_small(&lines), (vec![1, 1, 0, 0], 2));
    }

    #[test]
    fn with_plenty_of_speech_the_floor_changes_nothing() {
        let prints: [&[f32]; 4] = [&[1.0, 0.0, 0.0], &[0.0, 1.0, 0.0], &[1.0, 0.0, 0.0], &[0.6, 0.6, 0.5]];
        let lines: Vec<Spoken> = (0..30).map(|i| spoken([4, 9, 4, 2][i % 4], 4_000, prints[i % 4])).collect();
        let (voices, count) = fold_small(&lines);
        assert_eq!(count, 3);
        assert_eq!(voices, (0..30).map(|i| [0, 1, 0, 2][i % 4]).collect::<Vec<_>>());
    }
}
