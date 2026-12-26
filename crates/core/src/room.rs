//! The room Windows leaves for windows. It should not keep any free for a taskbar that nobody sees.

/// Left, top, right, bottom.
pub type Sides = [i32; 4];

/// The edge of the screen a taskbar lies along, as a place in `Sides`, and how thick it is.
fn lies(screen: Sides, bar: Sides) -> (usize, i32) {
    let (w, h) = (bar[2] - bar[0], bar[3] - bar[1]);
    if w > h {
        (if bar[1] + bar[3] > screen[1] + screen[3] { 3 } else { 1 }, h)
    } else {
        (if bar[0] + bar[2] > screen[0] + screen[2] { 2 } else { 0 }, w)
    }
}

/// What the room of a screen should be when the place of its hidden taskbar is still kept free, or nothing when it is not.
/// `ours` is what this bar keeps free itself: along the top or the bottom, and how much.
pub fn without_taskbar(screen: Sides, room: Sides, bar: Sides, ours: Option<(bool, i32)>) -> Option<Sides> {
    let (side, thick) = lies(screen, bar);
    let keep = ours.filter(|(top, _)| side == if *top { 1 } else { 3 }).map_or(0, |o| o.1);
    let gap = (screen[side] - room[side]).abs();
    // Thicker than the taskbar: another program keeps something free there too, and that is its business.
    if thick <= 0 || gap <= keep + 1 || gap > thick.max(keep) + 1 {
        return None;
    }
    let mut room = room;
    room[side] = if side < 2 { screen[side] + keep } else { screen[side] - keep };
    Some(room)
}

#[cfg(test)]
mod tests {
    use super::*;
    const WIDE: Sides = [0, 0, 3440, 1440];
    const OURS: Option<(bool, i32)> = Some((false, 58));

    #[test]
    fn a_hidden_taskbar_at_the_side_keeps_no_room() {
        let bar = [3392, 0, 3440, 1440];
        assert_eq!(without_taskbar(WIDE, [0, 0, 3392, 1382], bar, OURS), Some([0, 0, 3440, 1382]));
        assert_eq!(without_taskbar(WIDE, [0, 0, 3440, 1382], bar, OURS), None, "all is well");
        assert_eq!(without_taskbar(WIDE, [48, 0, 3440, 1382], [0, 0, 48, 1440], OURS), Some([0, 0, 3440, 1382]));
        // It has moved out of sight already, and its place is still kept.
        assert_eq!(without_taskbar(WIDE, [0, 0, 3392, 1382], [3438, 0, 3486, 1440], OURS), Some([0, 0, 3440, 1382]));
    }
    #[test]
    fn our_own_strip_stays() {
        let bar = [0, 1392, 3440, 1440];
        assert_eq!(without_taskbar(WIDE, [0, 0, 3440, 1382], bar, OURS), None);
        assert_eq!(without_taskbar(WIDE, [0, 0, 3440, 1392], bar, None), Some(WIDE), "the bar hides itself, so nothing is kept");
        assert_eq!(without_taskbar(WIDE, [0, 58, 3440, 1392], bar, Some((true, 58))), Some([0, 58, 3440, 1440]));
    }
    #[test]
    fn what_other_programs_keep_free_is_theirs() {
        assert_eq!(without_taskbar(WIDE, [0, 0, 3292, 1382], [3392, 0, 3440, 1440], OURS), None);
        assert_eq!(without_taskbar(WIDE, [100, 0, 3440, 1382], [3392, 0, 3440, 1440], OURS), None);
    }
    #[test]
    fn a_screen_left_of_the_main_one() {
        let screen = [-1920, 200, 0, 1280];
        assert_eq!(without_taskbar(screen, [-1920, 200, -48, 1222], [-48, 200, 0, 1280], OURS), Some([-1920, 200, 0, 1222]));
        assert_eq!(without_taskbar(screen, screen, [0, 0, 0, 0], OURS), None);
    }
}
