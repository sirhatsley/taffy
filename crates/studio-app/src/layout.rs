//! Automatic layout for the graph view. Everything flows left to right into the
//! output, in columns, with front inputs above back ones.

/// The space between columns, and between nodes in a column.
pub const GAP: [f32; 2] = [50.0, 24.0];

/// Returns the top left corner of each node. `sizes` are widths and heights.
/// `inputs` lists what feeds each node, front to back, and `output` is the node
/// that everything ends at. It is placed at the origin.
pub fn arrange(sizes: &[[f32; 2]], inputs: &[Vec<usize>], output: usize) -> Vec<[f32; 2]> {
    let count = sizes.len();
    let mut outputs = vec![vec![]; count];
    for (to, from) in inputs.iter().enumerate() {
        from.iter().for_each(|f| outputs[*f].push(to));
    }
    // Front to back from the output, then anything that isn't connected to it.
    let mut order = vec![];
    let mut seen = vec![false; count];
    let loose = (0..count).filter(|i| outputs[*i].is_empty() && *i != output);
    // The last start only matters for loops, which a valid scene doesn't have.
    for start in [output].into_iter().chain(loose).chain(0..count) {
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                order.push(i);
                stack.extend(inputs[i].iter().rev());
            }
        }
    }

    // A node goes in the column before the first thing it feeds.
    let mut column: Vec<usize> = (0..count).map(|i| usize::from(i != output)).collect();
    for _ in 0..count {
        let mut changed = false;
        for (to, from) in inputs.iter().enumerate() {
            for f in from {
                if column[*f] <= column[to] && column[to] < count {
                    (column[*f], changed) = (column[to] + 1, true);
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut columns: Vec<Vec<usize>> = vec![vec![]; column.iter().max().map_or(0, |c| c + 1)];
    order.iter().for_each(|i| columns[column[*i]].push(*i));

    let mut out = vec![[0.0; 2]; count];
    let mut right = 0.0;
    for (i, nodes) in columns.iter().enumerate() {
        let width = nodes.iter().map(|i| sizes[*i][0]).fold(0.0, f32::max);
        // The output's column starts at zero, and the others end where it does.
        let left = if i == 0 { 0.0 } else { right - width };
        let mut y = 0.0;
        for n in nodes {
            out[*n] = [left, y];
            y += sizes[*n][1] + GAP[1];
        }
        right = left - GAP[0];
    }

    // Move each column towards what it is connected to, first from the output
    // to the sources and then back, without changing its order.
    for round in 0..12 {
        let forward = round % 2 == 0;
        let order: Vec<usize> = if forward { (0..columns.len()).collect() } else { (0..columns.len()).rev().collect() };
        for c in order {
            let nodes = &columns[c];
            let mut wanted = vec![];
            for n in nodes {
                let near = if forward { &outputs[*n] } else { &inputs[*n] };
                let sum: f32 = near.iter().map(|i| out[*i][1]).sum();
                wanted.push(if near.is_empty() { out[*n][1] } else { sum / near.len() as f32 });
            }
            let heights: Vec<f32> = nodes.iter().map(|n| sizes[*n][1] + GAP[1]).collect();
            for (n, y) in nodes.iter().zip(spread(&wanted, &heights)) {
                out[*n][1] = y;
            }
        }
    }
    let origin = out.get(output).copied().unwrap_or_default();
    out.iter_mut().for_each(|p| *p = [p[0] - origin[0], p[1] - origin[1]]);
    out
}

/// Puts things as close as possible to where they want to be, in order and
/// without overlaps.
fn spread(wanted: &[f32], heights: &[f32]) -> Vec<f32> {
    // Without the heights, "no overlaps" means "never decreasing". Neighbors
    // that would decrease move together to their average.
    let mut runs: Vec<(f32, usize)> = vec![];
    let mut before = 0.0;
    for (y, h) in wanted.iter().zip(heights) {
        runs.push((y - before, 1));
        before += h;
        while let [.., a, b] = runs[..]
            && a.0 > b.0
        {
            let count = a.1 + b.1;
            runs.truncate(runs.len() - 2);
            runs.push(((a.0 * a.1 as f32 + b.0 * b.1 as f32) / count as f32, count));
        }
    }
    let mut before = 0.0;
    let starts = runs.into_iter().flat_map(|(y, count)| std::iter::repeat_n(y, count));
    let place = |(start, h): (f32, &f32)| {
        before += h;
        start + before - h
    };
    starts.zip(heights).map(place).collect()
}

/// The nearest free place for a node at or below a point.
pub fn free_place(mut at: [f32; 2], size: [f32; 2], taken: &[([f32; 2], [f32; 2])]) -> [f32; 2] {
    let hits = |at: [f32; 2]| {
        let apart = |k: usize, p: &[f32; 2], s: &[f32; 2]| at[k] >= p[k] + s[k] || p[k] >= at[k] + size[k];
        taken.iter().filter(move |(p, s)| !apart(0, p, s) && !apart(1, p, s)).map(|(p, s)| p[1] + s[1]).reduce(f32::max)
    };
    while let Some(bottom) = hits(at) {
        // At least a little, however large the numbers are.
        at[1] = (bottom + GAP[1]).max(at[1].next_up());
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlaps(at: &[[f32; 2]], sizes: &[[f32; 2]]) -> bool {
        let hit = |a: usize, b: usize| (0..2).all(|k| at[a][k] + 0.01 < at[b][k] + sizes[b][k] && at[b][k] + 0.01 < at[a][k] + sizes[a][k]);
        (0..at.len()).any(|a| (0..a).any(|b| hit(a, b)))
    }

    #[test]
    fn a_chain_is_a_straight_line_and_front_inputs_are_on_top() {
        let sizes = [[100.0, 40.0], [100.0, 90.0], [150.0, 60.0]];
        let at = arrange(&sizes, &[vec![1], vec![2], vec![]], 0);
        assert_eq!(at, [[0.0, 0.0], [-150.0, 0.0], [-350.0, 0.0]]);
        let at = arrange(&[[100.0, 40.0]; 4], &[vec![2, 3, 1], vec![], vec![], vec![]], 0);
        assert!(at[2][1] < at[3][1] && at[3][1] < at[1][1]);
        // The output sits in the middle.
        assert!((at[3][1]).abs() < 0.01, "{at:?}");
        assert_eq!(arrange(&[[9.0, 9.0]], &[vec![]], 0), [[0.0, 0.0]]);
    }

    #[test]
    fn any_graph_flows_to_the_right_without_overlaps() {
        let mut seed = 7u64;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..500 {
            let count = 1 + random(30);
            let sizes: Vec<[f32; 2]> = (0..count).map(|_| [100.0 + random(80) as f32, 30.0 + random(200) as f32]).collect();
            // Feeding only lower numbers can't make a loop.
            let mut inputs = vec![vec![]; count];
            for from in 1..count {
                for _ in 0..random(3) {
                    let to = random(from);
                    if !inputs[to].contains(&from) {
                        inputs[to].push(from);
                    }
                }
            }
            let at = arrange(&sizes, &inputs, 0);
            assert!(!overlaps(&at, &sizes) && at[0] == [0.0, 0.0]);
            for (to, from) in inputs.iter().enumerate() {
                assert!(from.iter().all(|f| at[*f][0] + sizes[*f][0] < at[to][0]));
            }
        }
        // A loop, which only a damaged scene has, still finishes.
        arrange(&[[9.0, 9.0]; 3], &[vec![], vec![2], vec![1]], 0);
    }

    #[test]
    fn a_free_place_is_below_whatever_is_there() {
        let taken = [([0.0, 0.0], [100.0, 50.0]), ([50.0, 60.0], [100.0, 50.0])];
        assert_eq!(free_place([200.0, 5.0], [100.0, 50.0], &taken), [200.0, 5.0]);
        let at = free_place([10.0, 10.0], [100.0, 50.0], &taken);
        assert_eq!(at, [10.0, 134.0]);
        free_place([0.0, 1e30], [100.0, 50.0], &[([0.0, 1e30], [100.0, 50.0])]);
    }
}
