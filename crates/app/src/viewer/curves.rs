//! The curve editor's rules, without UI code: a curve is edited as its points, from 0 to 255 each
//! way, its two ends among them. A press on a point drags it; anywhere else it adds one there. A
//! point dragged stays between its neighbors, and an end only goes up and down; a point dragged
//! off the editor, or double-clicked, goes, though never an end.

/// How close across, in levels, a point comes to its neighbors.
const MIN_GAP: f32 = 4.0;

/// A curve's points as the editor edits them: in order across, with its ends, `[0, 0]` and
/// `[255, 255]` for a straight line.
pub fn editable(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return vec![[0.0, 0.0], [255.0, 255.0]];
    }
    let mut points = points.to_vec();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]));
    points
}

/// Whether the point at `index` is an end of the curve, which stays.
pub fn is_end(points: &[[f32; 2]], index: usize) -> bool {
    index == 0 || index + 1 >= points.len()
}

/// The point nearest `at`, if it's within `reach` levels.
pub fn point_at(points: &[[f32; 2]], at: [f32; 2], reach: f32) -> Option<usize> {
    let distance = |point: &[f32; 2]| (point[0] - at[0]).hypot(point[1] - at[1]);
    points
        .iter()
        .enumerate()
        .map(|(index, point)| (index, distance(point)))
        .filter(|&(_, distance)| distance <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// `points` with a point added at `at`, kept within the levels, and where it went; `None` when
/// it would be too close across to a point there, or past an end.
pub fn added(points: &[[f32; 2]], at: [f32; 2]) -> Option<(Vec<[f32; 2]>, usize)> {
    let at = at.map(|level| level.clamp(0.0, 255.0));
    let index = points.iter().position(|point| point[0] > at[0])?;
    if index == 0 || at[0] - points[index - 1][0] < MIN_GAP || points[index][0] - at[0] < MIN_GAP {
        return None;
    }
    let mut points = points.to_vec();
    points.insert(index, at);
    Some((points, index))
}

/// `points` with the point at `index` dragged to `to`: within the levels, an end only up and
/// down, and another between its neighbors.
pub fn moved(points: &[[f32; 2]], index: usize, to: [f32; 2]) -> Vec<[f32; 2]> {
    let mut points = points.to_vec();
    let Some(point) = points.get(index).copied() else {
        return points;
    };
    let y = to[1].clamp(0.0, 255.0);
    let x = if is_end(&points, index) {
        point[0]
    } else {
        let low = points[index - 1][0] + MIN_GAP;
        let high = points[index + 1][0] - MIN_GAP;
        to[0].clamp(low, high.max(low))
    };
    points[index] = [x, y];
    points
}

/// `points` without the point at `index`, unless it's an end.
pub fn removed(points: &[[f32; 2]], index: usize) -> Vec<[f32; 2]> {
    let mut points = points.to_vec();
    if !is_end(&points, index) && index < points.len() {
        points.remove(index);
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRAIGHT: [[f32; 2]; 2] = [[0.0, 0.0], [255.0, 255.0]];

    #[test]
    fn a_straight_line_is_edited_as_its_two_ends() {
        assert_eq!(editable(&[]), STRAIGHT);
        let points = editable(&[[255.0, 230.0], [0.0, 20.0], [128.0, 100.0]]);
        assert_eq!(points, [[0.0, 20.0], [128.0, 100.0], [255.0, 230.0]]);
        assert!(is_end(&points, 0) && is_end(&points, 2) && !is_end(&points, 1));
    }

    #[test]
    fn a_press_finds_the_nearest_point_within_reach() {
        let points = [[0.0, 0.0], [100.0, 90.0], [110.0, 120.0], [255.0, 255.0]];
        assert_eq!(point_at(&points, [104.0, 95.0], 8.0), Some(1));
        assert_eq!(point_at(&points, [109.0, 118.0], 8.0), Some(2));
        assert_eq!(point_at(&points, [180.0, 30.0], 8.0), None);
    }

    #[test]
    fn a_point_is_added_where_pressed_unless_too_close_to_another() {
        let (points, index) = added(&STRAIGHT, [64.0, 40.0]).unwrap();
        assert_eq!(points, [[0.0, 0.0], [64.0, 40.0], [255.0, 255.0]]);
        assert_eq!(index, 1);
        assert!(added(&points, [66.0, 90.0]).is_none(), "too close across");
        assert!(
            added(&points, [2.0, 90.0]).is_none(),
            "too close to the end"
        );
        // Kept within the levels.
        let (points, _) = added(&points, [128.0, 300.0]).unwrap();
        assert_eq!(points[2], [128.0, 255.0]);
    }

    #[test]
    fn a_point_moves_between_its_neighbors_and_an_end_only_up_and_down() {
        let points = [[0.0, 0.0], [64.0, 40.0], [192.0, 210.0], [255.0, 255.0]];

        assert_eq!(moved(&points, 1, [80.0, 70.0])[1], [80.0, 70.0]);
        assert_eq!(moved(&points, 1, [250.0, 70.0])[1], [188.0, 70.0]);
        assert_eq!(moved(&points, 2, [-30.0, -10.0])[2], [68.0, 0.0]);
        assert_eq!(moved(&points, 0, [40.0, 30.0])[0], [0.0, 30.0]);
        assert_eq!(moved(&points, 3, [200.0, 400.0])[3], [255.0, 255.0]);
    }

    #[test]
    fn a_point_goes_but_an_end_stays() {
        let points = [[0.0, 0.0], [64.0, 40.0], [255.0, 255.0]];
        assert_eq!(removed(&points, 1), STRAIGHT);
        assert_eq!(removed(&points, 0), points);
        assert_eq!(removed(&points, 2), points);
    }
}
