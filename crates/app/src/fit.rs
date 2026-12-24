//! The window on a small screen: wholly inside the free space of the screen it opens on, and drawn
//! smaller where a page wouldn't fit (#335).

use crate::metrics as m;

/// A rectangle in the desktop's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Px {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Where a window at `window` goes so that all of it, its frame too, lies in `free` (a screen
/// without its taskbar): no larger than that, and moved no further than needed.
pub fn inside(window: Px, free: Px) -> Px {
    let side = |from: i32, to: i32, least: i32, most: i32| {
        let long = (to - from).min(most - least);
        let from = from.clamp(least, most - long);
        (from, from + long)
    };
    let (left, right) = side(window.left, window.right, free.left, free.right);
    let (top, bottom) = side(window.top, window.bottom, free.top, free.bottom);
    Px {
        left,
        top,
        right,
        bottom,
    }
}

/// How much smaller everything is drawn in a client area of `points`: 1 when it holds the
/// reference screen's, on which every page fits. Less than half a percent short is whole: at a
/// scale such as 101 % the default window is a fraction of a pixel narrower than that.
pub fn shrink(points: [f32; 2]) -> f32 {
    let share = (points[0] / m::REF_CLIENT_W).min(points[1] / m::REF_CLIENT_H);
    if share > 0.995 { 1.0 } else { share.max(0.5) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(left: i32, top: i32, right: i32, bottom: i32) -> Px {
        Px {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The places Windows gave the window in test machines (#335), and other taskbars and screens.
    #[test]
    fn the_window_opens_inside_its_screens_free_space() {
        for (window, free, wanted) in [
            // 1024x768, Windows 11 and 10.
            ((156, 156, 1180, 946), (0, 0, 1024, 720), (0, 0, 1024, 720)),
            ((104, 104, 1128, 894), (0, 0, 1024, 728), (0, 0, 1024, 728)),
            // 1280x720, Windows 10: narrow enough, too high.
            (
                (156, 156, 1180, 915),
                (0, 0, 1280, 680),
                (156, 0, 1180, 680),
            ),
            // The taskbar at the left, and a screen left of the main one.
            ((0, 10, 1024, 800), (62, 0, 1920, 1080), (62, 10, 1086, 800)),
            (
                (-900, 500, 124, 1290),
                (-1920, 0, 0, 1040),
                (-1024, 250, 0, 1040),
            ),
            // It fits: it stays.
            (
                (104, 104, 1128, 894),
                (0, 0, 1920, 1032),
                (104, 104, 1128, 894),
            ),
        ] {
            let p = |(l, t, r, b)| px(l, t, r, b);
            assert_eq!(inside(p(window), p(free)), p(wanted), "{window:?}");
        }
    }

    /// Windows takes any scale from 100 to 500 %; whole pixels round the window's size.
    #[test]
    fn the_default_window_is_never_a_small_one() {
        for scale in [1.01_f32, 1.15] {
            let points = [m::CLIENT_W, m::CLIENT_H].map(|n| (n * scale).round() / scale);
            assert!(points[0] < m::REF_CLIENT_W, "{scale}: rounded up, no proof");
            assert_eq!(shrink(points), 1.0, "{scale}");
        }
    }

    #[test]
    fn a_page_is_drawn_smaller_only_where_it_wouldnt_fit() {
        assert_eq!(shrink([m::CLIENT_W, m::CLIENT_H]), 1.0);
        assert_eq!(shrink([m::REF_CLIENT_W, m::REF_CLIENT_H]), 1.0);
        // 1024x768 without the taskbar and the frame.
        assert_eq!(shrink([1008.0, 681.0]), 1.0);
        for points in [[1264.0, 633.0], [1008.0, 634.0], [904.0, 700.0]] {
            let s = shrink(points);
            assert!((0.5..1.0).contains(&s), "{points:?}: {s}");
            // In the smaller points the client area holds the whole reference screen.
            assert!(points[0] / s >= m::REF_CLIENT_W - 0.01, "{points:?}");
            assert!(points[1] / s >= m::REF_CLIENT_H - 0.01, "{points:?}");
        }
    }
}
