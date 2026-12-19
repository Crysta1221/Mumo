use super::*;

#[test]
fn only_outer_edges_of_a_group_are_rounded() {
    assert_eq!(row_edges(0, 1), (true, true));
    assert_eq!(row_edges(0, 4), (true, false));
    assert_eq!(row_edges(1, 4), (false, false));
    assert_eq!(row_edges(3, 4), (false, true));
}
