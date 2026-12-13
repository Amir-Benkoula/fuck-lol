use sim_core::{Cell, Fixed, NavGrid, Vec2};

const MAP: &str = include_str!("../../../content/map/proving-ground.map");

fn center(col: i32, row: i32) -> Vec2 {
    Vec2::new(
        Fixed::from_int(col * 64 + 32),
        Fixed::from_int(row * 64 + 32),
    )
}

fn grid() -> NavGrid {
    NavGrid::parse(MAP).expect("the proving ground parses")
}

#[test]
fn parses_with_the_expected_shape() {
    let g = grid();
    assert_eq!((g.width(), g.height()), (24, 16));
    assert_eq!(
        g.size(),
        Vec2::new(Fixed::from_int(1536), Fixed::from_int(1024))
    );
    assert!(g.is_walkable(Cell::new(11, 7)));
    assert!(!g.is_walkable(Cell::new(11, 6)));
    assert!(!g.is_walkable(Cell::new(11, 8)));
    assert!(g.is_walkable(Cell::new(18, 4)));
    assert!(!g.is_walkable(Cell::new(16, 4)));
}

#[test]
fn the_door_row_is_one_straight_leg() {
    assert_eq!(
        grid().find_path(center(2, 7), center(21, 7)),
        vec![center(21, 7)]
    );
}

#[test]
fn a_route_that_must_use_the_door_bends() {
    let g = grid();
    let from = center(2, 1);
    let path = g.find_path(from, center(21, 12));
    assert!(path.len() >= 2);
    assert_eq!(*path.last().unwrap(), center(21, 12));
    assert!(g.line_of_sight(from, path[0]));
    for pair in path.windows(2) {
        assert!(g.line_of_sight(pair[0], pair[1]));
    }
}

#[test]
fn the_pocket_is_unreachable_and_safe() {
    let g = grid();
    let path = g.find_path(center(2, 2), center(18, 4));
    let end = g.cell_of(*path.last().unwrap());
    assert!(g.is_walkable(end));
    assert_eq!(end.col.abs_diff(18).max(end.row.abs_diff(4)), 3);
}

#[test]
fn the_diagonal_gap_between_two_wall_corners_is_closed() {
    let g = grid();
    assert!(!g.line_of_sight(center(5, 10), center(4, 11)));
    assert!(g.find_path(center(5, 10), center(4, 11)).len() >= 2);
}
