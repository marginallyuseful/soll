/// Merge-base computation using two-frontier BFS.
///
/// Given two commit OIDs, we expand both frontiers alternately (breadth-first)
/// by reading parent OIDs. The first OID that has been seen by both frontiers
/// is the merge-base — the most recent common ancestor of the two commits.
///
/// This is a simplified algorithm that finds *a* merge-base (not necessarily
/// all merge-bases in the octopus case), which is sufficient for FileScope's
/// needs.
use std::collections::{HashSet, VecDeque};

/// Find a merge-base of two commits using two-frontier BFS.
///
/// `read_parents` is a callback that returns the parent OIDs of a given commit.
/// Returns `None` if no common ancestor exists (disjoint histories) or if the
/// callback fails to read a commit.
///
/// The algorithm alternates expanding frontier A and frontier B one level at
/// a time. This ensures we find the *closest* common ancestor first.
#[allow(clippy::type_complexity)]
pub fn merge_base(
    a: &[u8; 20],
    b: &[u8; 20],
    read_parents: &dyn Fn(&[u8; 20]) -> Option<Vec<[u8; 20]>>,
) -> Option<[u8; 20]> {
    // Quick check: if a == b, they are their own merge-base.
    if a == b {
        return Some(*a);
    }

    let mut seen_a: HashSet<[u8; 20]> = HashSet::new();
    let mut seen_b: HashSet<[u8; 20]> = HashSet::new();
    let mut queue_a: VecDeque<[u8; 20]> = VecDeque::new();
    let mut queue_b: VecDeque<[u8; 20]> = VecDeque::new();

    seen_a.insert(*a);
    seen_b.insert(*b);
    queue_a.push_back(*a);
    queue_b.push_back(*b);

    // Check if starting points are already in the other set.
    if seen_b.contains(a) {
        return Some(*a);
    }
    if seen_a.contains(b) {
        return Some(*b);
    }

    loop {
        let a_empty = queue_a.is_empty();
        let b_empty = queue_b.is_empty();

        if a_empty && b_empty {
            return None;
        }

        // Expand frontier A one level.
        if !a_empty {
            let level_size = queue_a.len();
            for _ in 0..level_size {
                let oid = queue_a.pop_front()?;
                if let Some(parents) = read_parents(&oid) {
                    for parent in parents {
                        if seen_b.contains(&parent) {
                            return Some(parent);
                        }
                        if seen_a.insert(parent) {
                            queue_a.push_back(parent);
                        }
                    }
                }
            }
        }

        // Expand frontier B one level.
        if !b_empty {
            let level_size = queue_b.len();
            for _ in 0..level_size {
                let oid = queue_b.pop_front()?;
                if let Some(parents) = read_parents(&oid) {
                    for parent in parents {
                        if seen_a.contains(&parent) {
                            return Some(parent);
                        }
                        if seen_b.insert(parent) {
                            queue_b.push_back(parent);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Build a mock commit graph and return a parent-reading closure.
    fn make_graph(edges: &[([u8; 20], Vec<[u8; 20]>)]) -> HashMap<[u8; 20], Vec<[u8; 20]>> {
        let mut map = HashMap::new();
        for (oid, parents) in edges {
            map.insert(*oid, parents.clone());
        }
        map
    }

    fn oid(n: u8) -> [u8; 20] {
        let mut o = [0u8; 20];
        o[0] = n;
        o
    }

    #[test]
    fn same_commit() {
        let a = oid(1);
        let graph = make_graph(&[(a, vec![])]);
        let result = merge_base(&a, &a, &|o| graph.get(o).cloned());
        assert_eq!(result, Some(a));
    }

    #[test]
    fn linear_history() {
        // c3 -> c2 -> c1 (root)
        let c1 = oid(1);
        let c2 = oid(2);
        let c3 = oid(3);
        let graph = make_graph(&[(c1, vec![]), (c2, vec![c1]), (c3, vec![c2])]);
        let result = merge_base(&c2, &c3, &|o| graph.get(o).cloned());
        assert_eq!(result, Some(c2));
    }

    #[test]
    fn diamond_merge_base() {
        //   c4 (main)
        //   |
        //   c3 ----+
        //   |      |
        //   c1     c2 (feature)
        //    \    /
        //     c0
        let c0 = oid(0);
        let c1 = oid(1);
        let c2 = oid(2);
        let c3 = oid(3);
        let c4 = oid(4);
        let graph = make_graph(&[
            (c0, vec![]),
            (c1, vec![c0]),
            (c2, vec![c0]),
            (c3, vec![c1]),
            (c4, vec![c3]),
        ]);
        let result = merge_base(&c4, &c2, &|o| graph.get(o).cloned());
        assert_eq!(result, Some(c0));
    }

    #[test]
    fn disjoint_returns_none() {
        let c1 = oid(1);
        let c2 = oid(2);
        let graph = make_graph(&[(c1, vec![]), (c2, vec![])]);
        let result = merge_base(&c1, &c2, &|o| graph.get(o).cloned());
        assert_eq!(result, None);
    }
}
