//! The room Windows leaves for windows, and whether it keeps some of it for a taskbar that nobody sees.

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

/// Whether a screen still keeps the place of its hidden taskbar free.
/// `ours` is what this bar keeps free itself: along the top or the bottom, and how much.
pub fn keeps(screen: Sides, room: Sides, bar: Sides, ours: Option<(bool, i32)>) -> bool {
    let (side, thick) = lies(screen, bar);
    let own = ours.filter(|(top, _)| side == if *top { 1 } else { 3 }).map_or(0, |o| o.1);
    let gap = (screen[side] - room[side]).abs();
    // Thicker than the taskbar: another program keeps something free there too, and that is its business.
    thick > 0 && gap > own + 1 && gap <= thick.max(own) + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    const WIDE: Sides = [0, 0, 3440, 1440];
    const OURS: Option<(bool, i32)> = Some((false, 58));

    #[test]
    fn a_taskbar_at_the_side_keeps_its_room() {
        let bar = [3392, 0, 3440, 1440];
        assert!(keeps(WIDE, [0, 0, 3392, 1382], bar, OURS));
        assert!(!keeps(WIDE, [0, 0, 3440, 1382], bar, OURS), "all is well");
        assert!(keeps(WIDE, [48, 0, 3440, 1382], [0, 0, 48, 1440], OURS));
        let second = [3440, 360, 5360, 1440];
        assert!(keeps(second, [3440, 360, 5312, 1382], [5312, 360, 5360, 1440], OURS));
    }
    #[test]
    fn below_our_own_strip_covers_it() {
        let bar = [0, 1392, 3440, 1440];
        assert!(!keeps(WIDE, [0, 0, 3440, 1382], bar, OURS));
        assert!(keeps(WIDE, [0, 58, 3440, 1392], bar, Some((true, 58))), "ours is at the top");
    }
    #[test]
    fn what_other_programs_keep_free_is_theirs() {
        assert!(!keeps(WIDE, [0, 0, 3292, 1382], [3392, 0, 3440, 1440], OURS));
        assert!(!keeps(WIDE, [100, 0, 3440, 1382], [3392, 0, 3440, 1440], OURS));
        assert!(!keeps(WIDE, WIDE, [0, 0, 0, 0], OURS));
    }
}
