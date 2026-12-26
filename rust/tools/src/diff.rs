use std::{fmt::Write, ops::Range};

struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

fn matches(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    if a.is_empty()
        || b.is_empty()
        || a.len() > 40000
        || b.len() > 40000
        || a.len().abs_diff(b.len()) > 1500
    {
        return None;
    }
    let limit = (a.len() + b.len()).min(1500);
    let offset = limit + 1;
    let mut frontier = vec![0; 2 * limit + 3];
    let mut trace = Vec::<i32>::new();
    for d in 0..=limit {
        for i in (offset - d..=offset + d).step_by(2) {
            let down = i == offset - d || i != offset + d && frontier[i - 1] < frontier[i + 1];
            let mut x = if down {
                frontier[i + 1]
            } else {
                frontier[i - 1] + 1
            };
            let mut y = x + offset - i;
            while x < a.len() && y < b.len() && a[x] == b[y] {
                x += 1;
                y += 1
            }
            frontier[i] = x;
            trace.push(x as i32);
            if x < a.len() || y < b.len() {
                continue;
            }
            let mut pairs = Vec::new();
            for step in (0..=d).rev() {
                let i = x + offset - y;
                let at = |index: usize| {
                    trace[(step - 1) * step / 2 + (index + step - 1 - offset) / 2] as usize
                };
                let (px, py) = if step == 0 {
                    (0, 0)
                } else {
                    let prev = if i == offset - step || i != offset + step && at(i - 1) < at(i + 1)
                    {
                        i + 1
                    } else {
                        i - 1
                    };
                    let px = at(prev);
                    (px, px + offset - prev)
                };
                while x > px && y > py {
                    x -= 1;
                    y -= 1;
                    pairs.push((x, y))
                }
                x = px;
                y = py;
            }
            pairs.reverse();
            return Some(pairs);
        }
    }
    None
}

fn changes(a: &[&str], b: &[&str]) -> Vec<Change> {
    let prefix = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &a[prefix..a.len() - suffix];
    let b = &b[prefix..b.len() - suffix];
    let mut out = Vec::new();
    let (mut x, mut y) = (0, 0);
    for (i, j) in matches(a, b)
        .unwrap_or_default()
        .into_iter()
        .chain([(a.len(), b.len())])
    {
        if x < i || y < j {
            out.push(Change {
                old: prefix + x..prefix + i,
                new: prefix + y..prefix + j,
            })
        }
        x = i + 1;
        y = j + 1;
    }
    out
}

pub fn short(old: &str, new: &str, name: &str) -> String {
    if old == new {
        return String::new();
    }
    let a: Vec<_> = old.split('\n').collect();
    let b: Vec<_> = new.split('\n').collect();
    let changed = changes(&a, &b);
    let mut out = format!("--- a/{name}\n+++ b/{name}\n");
    for group in changed.chunk_by(|l, r| r.old.start - l.old.end <= 6) {
        let first = &group[0];
        let last = group.last().unwrap();
        let start = first.old.start.saturating_sub(3);
        let end = (last.old.end + 3).min(a.len());
        let other = first.new.start - (first.old.start - start);
        let other_end = last.new.end + (end - last.old.end);
        let header = |lo: usize, hi: usize| format!("{},{}", lo + usize::from(lo != hi), hi - lo);
        writeln!(
            out,
            "@@ -{} +{} @@",
            header(start, end),
            header(other, other_end)
        )
        .unwrap();
        let mut pos = start;
        for change in group {
            for line in &a[pos..change.old.start] {
                writeln!(out, " {line}").unwrap()
            }
            for line in &a[change.old.clone()] {
                writeln!(out, "-{line}").unwrap()
            }
            for line in &b[change.new.clone()] {
                writeln!(out, "+{line}").unwrap()
            }
            pos = change.old.end;
        }
        for line in &a[pos..end] {
            writeln!(out, " {line}").unwrap()
        }
    }
    let count = out.split('\n').count();
    if count > 80 {
        let end = out.match_indices('\n').nth(79).unwrap().0;
        out.truncate(end);
        write!(out, "\n… {} more diff lines", count - 80).unwrap();
    }
    out
}
