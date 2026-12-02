use std::{collections::HashMap, ops::Range};

const LCS_CELLS: usize = 160_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hunk {
    pub lines: [Range<usize>; 2],
    pub bytes: [Range<usize>; 2],
}

pub(super) fn compare(left: &str, right: &str) -> Vec<Hunk> {
    let starts = [line_starts(left), line_starts(right)];
    let lines = [
        starts[0]
            .windows(2)
            .map(|gap| &left[gap[0]..gap[1]])
            .collect::<Vec<_>>(),
        starts[1]
            .windows(2)
            .map(|gap| &right[gap[0]..gap[1]])
            .collect::<Vec<_>>(),
    ];
    let mut changes = Vec::new();
    compare_gap(&lines[0], &lines[1], 0, 0, 0, &mut changes);
    changes
        .into_iter()
        .map(|lines| {
            let bytes = std::array::from_fn(|side| {
                starts[side][lines[side].start]..starts[side][lines[side].end]
            });
            Hunk { lines, bytes }
        })
        .collect()
}

pub(super) fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut bytes = text.bytes().enumerate().peekable();
    while let Some((index, byte)) = bytes.next() {
        let end = match byte {
            b'\r' if bytes.peek().is_some_and(|&(_, next)| next == b'\n') => {
                bytes.next().unwrap().0 + 1
            }
            b'\r' | b'\n' => index + 1,
            _ => continue,
        };
        starts.push(end);
    }
    if starts.last() != Some(&text.len()) {
        starts.push(text.len());
    }
    starts
}

fn compare_gap(
    mut left: &[&str],
    mut right: &[&str],
    mut left_offset: usize,
    mut right_offset: usize,
    depth: usize,
    changes: &mut Vec<[Range<usize>; 2]>,
) {
    let prefix = left
        .iter()
        .zip(right.iter())
        .take_while(|(a, b)| a == b)
        .count();
    left_offset += prefix;
    right_offset += prefix;
    left = &left[prefix..];
    right = &right[prefix..];
    let suffix = left
        .iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    left = &left[..left.len() - suffix];
    right = &right[..right.len() - suffix];
    if left.is_empty() && right.is_empty() {
        return;
    }
    if left.is_empty() || right.is_empty() || depth >= 16 {
        changes.push([
            left_offset..left_offset + left.len(),
            right_offset..right_offset + right.len(),
        ]);
        return;
    }
    let anchors = if left.len().saturating_mul(right.len()) <= LCS_CELLS {
        lcs(left, right)
    } else {
        unique_anchors(left, right)
    };
    if anchors.is_empty() {
        changes.push([
            left_offset..left_offset + left.len(),
            right_offset..right_offset + right.len(),
        ]);
        return;
    }
    let mut start = (0, 0);
    for (i, j) in anchors.into_iter().chain([(left.len(), right.len())]) {
        compare_gap(
            &left[start.0..i],
            &right[start.1..j],
            left_offset + start.0,
            right_offset + start.1,
            depth + 1,
            changes,
        );
        start = (i + 1, j + 1);
    }
}

fn lcs(left: &[&str], right: &[&str]) -> Vec<(usize, usize)> {
    let width = right.len() + 1;
    let mut lengths = vec![0_u32; (left.len() + 1) * width];
    for i in (0..left.len()).rev() {
        for j in (0..right.len()).rev() {
            lengths[i * width + j] = if left[i] == right[j] {
                lengths[(i + 1) * width + j + 1] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
        }
    }
    let mut result = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if left[i] == right[j] {
            result.push((i, j));
            i += 1;
            j += 1;
        } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    result
}

fn unique_anchors(left: &[&str], right: &[&str]) -> Vec<(usize, usize)> {
    fn positions<'a>(lines: &[&'a str]) -> HashMap<&'a str, Option<usize>> {
        let mut found = HashMap::with_capacity(lines.len());
        for (index, &value) in lines.iter().enumerate() {
            found
                .entry(value)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(index));
        }
        found
    }
    let left_positions = positions(left);
    let right_positions = positions(right);
    let pairs: Vec<_> = left
        .iter()
        .enumerate()
        .filter_map(|(index, text)| {
            left_positions.get(text).copied().flatten()?;
            right_positions
                .get(text)
                .copied()
                .flatten()
                .map(|right| (index, right))
        })
        .collect();
    let mut tails: Vec<usize> = Vec::new();
    let mut before = vec![None; pairs.len()];
    for (index, &(_, right)) in pairs.iter().enumerate() {
        let position = tails.partition_point(|&existing| pairs[existing].1 < right);
        before[index] = position.checked_sub(1).map(|i| tails[i]);
        if position == tails.len() {
            tails.push(index);
        } else {
            tails[position] = index;
        }
    }
    let mut result = Vec::with_capacity(tails.len());
    let mut current = tails.last().copied();
    while let Some(index) = current {
        result.push(pairs[index]);
        current = before[index];
    }
    result.reverse();
    result
}

pub(super) fn unchanged_folds(hunks: &[Hunk], side: usize, count: usize) -> Vec<Range<usize>> {
    let mut folds = Vec::new();
    let mut start = 0;
    for range in hunks
        .iter()
        .map(|hunk| hunk.lines[side].clone())
        .chain([count..count])
    {
        if range.start.saturating_sub(start) >= 6 {
            let end = range.start.saturating_sub(3);
            if start + 3 < end {
                folds.push(start + 3..end);
            }
        }
        start = range.end;
    }
    folds
}

pub(super) fn opposite_line(hunks: &[Hunk], side: usize, line: usize) -> usize {
    let mut offset = 0;
    for hunk in hunks {
        let here = &hunk.lines[side];
        let there = &hunk.lines[1 - side];
        if line < here.start {
            break;
        }
        if line < here.end {
            return there.start + (line - here.start).min(there.len().saturating_sub(1));
        }
        offset = there.end as isize - here.end as isize;
    }
    line.saturating_add_signed(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_separate_and_keep_raw_unicode_line_ending_bytes() {
        let left = "首行\r\n旧文\r\n同一行\n末尾";
        let right = "首行\r\n新文\r\n同一行\n追加\n末尾";
        let hunks = compare(left, right);
        assert_eq!(hunks.len(), 2);
        assert_eq!(&left[hunks[0].bytes[0].clone()], "旧文\r\n");
        assert_eq!(&right[hunks[0].bytes[1].clone()], "新文\r\n");
        assert!(hunks[1].bytes[0].is_empty());
        assert_eq!(&right[hunks[1].bytes[1].clone()], "追加\n");
        assert_eq!(opposite_line(&hunks, 1, 4), 3);
    }

    #[test]
    fn distinct_distant_changes_do_not_merge_across_large_matching_sections() {
        let left = (0..1000).map(|n| format!("原文 {n}\n")).collect::<String>();
        let right =
            left.replacen("原文 3\n", "新文 3\n", 1)
                .replacen("原文 997\n", "新文 997\n", 1);
        let hunks = compare(&left, &right);
        assert_eq!(hunks.len(), 2);
        assert_eq!(unchanged_folds(&hunks, 0, 1000), vec![7..994]);
    }
}
