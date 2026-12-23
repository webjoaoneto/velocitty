//! Split pane tree model for a tab.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitAxis {
    /// Side-by-side panes arranged horizontally (`flex_row`).
    Vertical,
    /// Stacked panes arranged vertically (`flex_col`).
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PaneRect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

#[derive(Clone, Debug)]
pub enum SplitNode<T> {
    Leaf(T),
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<SplitNode<T>>,
        second: Box<SplitNode<T>>,
    },
}

#[derive(Clone, Debug)]
pub struct TabSplitState<T> {
    pub root: SplitNode<T>,
    pub focused_pane_id: u64,
}

impl<T> SplitNode<T> {
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    pub fn first_leaf(&self) -> &T {
        match self {
            Self::Leaf(item) => item,
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    pub fn collect_leaves(&self, out: &mut Vec<T>)
    where
        T: Clone,
    {
        match self {
            Self::Leaf(item) => out.push(item.clone()),
            Self::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    fn collect_leaf_rects<'a>(&'a self, rect: PaneRect, out: &mut Vec<(&'a T, PaneRect)>) {
        match self {
            Self::Leaf(item) => out.push((item, rect)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let r = ratio.clamp(0.15, 0.85);
                match axis {
                    SplitAxis::Vertical => {
                        let split_x = rect.x0 + (rect.x1 - rect.x0) * r;
                        first.collect_leaf_rects(
                            PaneRect {
                                x1: split_x,
                                ..rect
                            },
                            out,
                        );
                        second.collect_leaf_rects(
                            PaneRect {
                                x0: split_x,
                                ..rect
                            },
                            out,
                        );
                    }
                    SplitAxis::Horizontal => {
                        let split_y = rect.y0 + (rect.y1 - rect.y0) * r;
                        first.collect_leaf_rects(
                            PaneRect {
                                y1: split_y,
                                ..rect
                            },
                            out,
                        );
                        second.collect_leaf_rects(
                            PaneRect {
                                y0: split_y,
                                ..rect
                            },
                            out,
                        );
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub fn ratio_at_path(&self, path: &[bool]) -> Option<f32> {
        match self {
            Self::Leaf(_) => None,
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => match path.split_first() {
                None => Some(*ratio),
                Some((&false, rest)) => first.ratio_at_path(rest),
                Some((&true, rest)) => second.ratio_at_path(rest),
            },
        }
    }

    pub fn set_ratio_at_path(&mut self, path: &[bool], new_ratio: f32) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => match path.split_first() {
                None => {
                    *ratio = new_ratio.clamp(0.15, 0.85);
                    true
                }
                Some((&false, rest)) => first.set_ratio_at_path(rest, new_ratio),
                Some((&true, rest)) => second.set_ratio_at_path(rest, new_ratio),
            },
        }
    }

    pub fn extent_fraction_at_path(&self, path: &[bool], target_axis: SplitAxis) -> f32 {
        match (self, path.split_first()) {
            (
                Self::Split {
                    axis,
                    ratio,
                    first,
                    second,
                },
                Some((&go_second, rest)),
            ) => {
                let r = ratio.clamp(0.15, 0.85);
                let factor = if *axis == target_axis {
                    if go_second { 1.0 - r } else { r }
                } else {
                    1.0
                };
                let child = if go_second { second } else { first };
                factor * child.extent_fraction_at_path(rest, target_axis)
            }
            _ => 1.0,
        }
    }

    pub fn neighbor_in_direction<F>(&self, is_focused: &F, dir: PaneDirection) -> Option<&T>
    where
        F: Fn(&T) -> bool,
    {
        const EPS: f32 = 1e-4;
        let mut rects = Vec::new();
        self.collect_leaf_rects(
            PaneRect {
                x0: 0.0,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            },
            &mut rects,
        );
        let cur = rects.iter().find(|(item, _)| is_focused(item))?.1;

        let mut best_overlap: Option<(&T, (f32, f32, f32))> = None;
        let mut best_any: Option<(&T, (f32, f32))> = None;

        for (candidate, r) in rects {
            if is_focused(candidate) {
                continue;
            }
            let (in_dir, primary_dist, overlap, center_dist) = match dir {
                PaneDirection::Left => (
                    r.x1 <= cur.x0 + EPS,
                    (cur.x0 - r.x1).max(0.0),
                    (cur.y1.min(r.y1) - cur.y0.max(r.y0)).max(0.0),
                    ((cur.y0 + cur.y1) - (r.y0 + r.y1)).abs() * 0.5,
                ),
                PaneDirection::Right => (
                    r.x0 >= cur.x1 - EPS,
                    (r.x0 - cur.x1).max(0.0),
                    (cur.y1.min(r.y1) - cur.y0.max(r.y0)).max(0.0),
                    ((cur.y0 + cur.y1) - (r.y0 + r.y1)).abs() * 0.5,
                ),
                PaneDirection::Up => (
                    r.y1 <= cur.y0 + EPS,
                    (cur.y0 - r.y1).max(0.0),
                    (cur.x1.min(r.x1) - cur.x0.max(r.x0)).max(0.0),
                    ((cur.x0 + cur.x1) - (r.x0 + r.x1)).abs() * 0.5,
                ),
                PaneDirection::Down => (
                    r.y0 >= cur.y1 - EPS,
                    (r.y0 - cur.y1).max(0.0),
                    (cur.x1.min(r.x1) - cur.x0.max(r.x0)).max(0.0),
                    ((cur.x0 + cur.x1) - (r.x0 + r.x1)).abs() * 0.5,
                ),
            };
            if !in_dir {
                continue;
            }
            if overlap > EPS {
                let score = (primary_dist, -overlap, center_dist);
                if best_overlap.as_ref().is_none_or(|(_, best)| score < *best) {
                    best_overlap = Some((candidate, score));
                }
            } else {
                let score = (primary_dist, center_dist);
                if best_any.as_ref().is_none_or(|(_, best)| score < *best) {
                    best_any = Some((candidate, score));
                }
            }
        }

        best_overlap
            .map(|(leaf, _)| leaf)
            .or_else(|| best_any.map(|(leaf, _)| leaf))
    }

    pub fn cycle_pane<F>(&self, is_focused: &F, forward: bool) -> Option<&T>
    where
        F: Fn(&T) -> bool,
    {
        let mut rects = Vec::new();
        self.collect_leaf_rects(
            PaneRect {
                x0: 0.0,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            },
            &mut rects,
        );
        if rects.len() <= 1 {
            return None;
        }
        let pos = rects.iter().position(|(item, _)| is_focused(item))?;
        let next_pos = if forward {
            (pos + 1) % rects.len()
        } else {
            (pos + rects.len() - 1) % rects.len()
        };
        Some(rects[next_pos].0)
    }

    pub fn find_by<F>(&self, pred: &F) -> Option<&T>
    where
        F: Fn(&T) -> bool,
    {
        match self {
            Self::Leaf(item) => pred(item).then_some(item),
            Self::Split { first, second, .. } => {
                first.find_by(pred).or_else(|| second.find_by(pred))
            }
        }
    }

    pub fn split_leaf<F>(&mut self, pred: &F, axis: SplitAxis, new_leaf: T) -> bool
    where
        F: Fn(&T) -> bool,
        T: Clone,
    {
        match self {
            Self::Leaf(item) if pred(item) => {
                let existing = item.clone();
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(Self::Leaf(existing)),
                    second: Box::new(Self::Leaf(new_leaf)),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(pred, axis, new_leaf.clone())
                    || second.split_leaf(pred, axis, new_leaf)
            }
        }
    }

    pub fn remove_leaf<F>(self, pred: &F) -> (Option<Self>, bool)
    where
        F: Fn(&T) -> bool,
    {
        match self {
            Self::Leaf(item) => {
                if pred(&item) {
                    (None, true)
                } else {
                    (Some(Self::Leaf(item)), false)
                }
            }
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (next_first, removed_first) = first.remove_leaf(pred);
                if removed_first {
                    return match next_first {
                        Some(f) => (
                            Some(Self::Split {
                                axis,
                                ratio,
                                first: Box::new(f),
                                second,
                            }),
                            true,
                        ),
                        None => (Some(*second), true),
                    };
                }
                let surviving_first = next_first.expect("unremoved branch cannot be None");
                let (next_second, removed_second) = second.remove_leaf(pred);
                if removed_second {
                    return match next_second {
                        Some(s) => (
                            Some(Self::Split {
                                axis,
                                ratio,
                                first: Box::new(surviving_first),
                                second: Box::new(s),
                            }),
                            true,
                        ),
                        None => (Some(surviving_first), true),
                    };
                }
                (
                    Some(Self::Split {
                        axis,
                        ratio,
                        first: Box::new(surviving_first),
                        second: Box::new(next_second.expect("unremoved branch cannot be None")),
                    }),
                    false,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recursive_splits_and_removals_preserve_siblings() {
        let mut tree = SplitNode::Leaf(1u64);
        assert_eq!(tree.pane_count(), 1);
        assert_eq!(*tree.first_leaf(), 1);

        assert!(tree.split_leaf(&|id| *id == 1, SplitAxis::Vertical, 2));
        assert_eq!(tree.pane_count(), 2);

        assert!(tree.split_leaf(&|id| *id == 2, SplitAxis::Horizontal, 3));
        assert_eq!(tree.pane_count(), 3);
        assert_eq!(tree.find_by(&|id| *id == 3), Some(&3));
        assert_eq!(tree.find_by(&|id| *id == 99), None);

        let mut leaves = Vec::new();
        tree.collect_leaves(&mut leaves);
        assert_eq!(leaves, vec![1, 2, 3]);

        // Removing missing leaf is a no-op
        let (tree, removed_missing) = tree.remove_leaf(&|id| *id == 42);
        assert!(!removed_missing);
        let tree = tree.unwrap();
        assert_eq!(tree.pane_count(), 3);

        // Remove leaf 2 -> collapses sub-split directly to leaf 3
        let (tree, removed_2) = tree.remove_leaf(&|id| *id == 2);
        assert!(removed_2);
        let tree = tree.unwrap();
        assert_eq!(tree.pane_count(), 2);
        let mut leaves = Vec::new();
        tree.collect_leaves(&mut leaves);
        assert_eq!(leaves, vec![1, 3]);

        // Remove leaf 1 -> promotes leaf 3 to root
        let (tree, removed_1) = tree.remove_leaf(&|id| *id == 1);
        assert!(removed_1);
        let tree = tree.unwrap();
        assert_eq!(tree.pane_count(), 1);
        assert_eq!(*tree.first_leaf(), 3);

        // Remove last leaf -> None
        let (tree, removed_3) = tree.remove_leaf(&|id| *id == 3);
        assert!(removed_3);
        assert!(tree.is_none());
    }

    #[test]
    fn directional_navigation_handles_grid_and_asymmetric_splits() {
        // 2x2 grid:
        // [1] | [3]
        // --- + ---
        // [2] | [4]
        let grid = SplitNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(SplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf(1u64)),
                second: Box::new(SplitNode::Leaf(2u64)),
            }),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf(3u64)),
                second: Box::new(SplitNode::Leaf(4u64)),
            }),
        };

        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 1, PaneDirection::Right),
            Some(&3)
        );
        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 1, PaneDirection::Down),
            Some(&2)
        );
        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 1, PaneDirection::Left),
            None
        );
        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 1, PaneDirection::Up),
            None
        );

        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 4, PaneDirection::Left),
            Some(&2)
        );
        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 4, PaneDirection::Up),
            Some(&3)
        );
        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 4, PaneDirection::Right),
            None
        );
        assert_eq!(
            grid.neighbor_in_direction(&|&id| id == 4, PaneDirection::Down),
            None
        );

        assert_eq!(grid.cycle_pane(&|&id| id == 4, true), Some(&1));
        assert_eq!(grid.cycle_pane(&|&id| id == 1, false), Some(&4));

        // Asymmetric L-split:
        // [1] | [2]
        // [1] | [3]
        let asym = SplitNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(SplitNode::Leaf(1u64)),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf(2u64)),
                second: Box::new(SplitNode::Leaf(3u64)),
            }),
        };

        assert_eq!(
            asym.neighbor_in_direction(&|&id| id == 2, PaneDirection::Left),
            Some(&1)
        );
        assert_eq!(
            asym.neighbor_in_direction(&|&id| id == 3, PaneDirection::Left),
            Some(&1)
        );
        assert_eq!(
            asym.neighbor_in_direction(&|&id| id == 2, PaneDirection::Down),
            Some(&3)
        );
        assert_eq!(
            asym.neighbor_in_direction(&|&id| id == 3, PaneDirection::Up),
            Some(&2)
        );
        assert_eq!(
            asym.neighbor_in_direction(&|&id| id == 1, PaneDirection::Right),
            Some(&2)
        );
    }

    #[test]
    fn split_ratio_updates_and_scales_nested_geometry() {
        let mut tree = SplitNode::Leaf(1u64);
        assert!(tree.split_leaf(&|id| *id == 1, SplitAxis::Vertical, 2));
        assert!(tree.split_leaf(&|id| *id == 2, SplitAxis::Vertical, 3));

        assert_eq!(tree.ratio_at_path(&[]), Some(0.5));
        assert!(tree.set_ratio_at_path(&[], 0.99));
        assert_eq!(tree.ratio_at_path(&[]), Some(0.85));
        assert!(tree.set_ratio_at_path(&[], 0.3));
        assert!((tree.ratio_at_path(&[]).unwrap() - 0.3).abs() < 1e-5);

        // Child on `true` branch (width 0.7) has extent fraction 0.7 along Vertical, 1.0 along Horizontal.
        assert!((tree.extent_fraction_at_path(&[true], SplitAxis::Vertical) - 0.7).abs() < 1e-5);
        assert!((tree.extent_fraction_at_path(&[true], SplitAxis::Horizontal) - 1.0).abs() < 1e-5);
        assert!(tree.set_ratio_at_path(&[true], 0.25));
        assert!((tree.ratio_at_path(&[true]).unwrap() - 0.25).abs() < 1e-5);
        assert!(!tree.set_ratio_at_path(&[false], 0.5));
    }
}
