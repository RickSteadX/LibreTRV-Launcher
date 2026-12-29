//! What the launcher asks of the system that it runs on. `windows` and `unix`, which is Linux,
//! answer the same questions; nothing else in the launcher asks which of them it is.

#[cfg_attr(windows, path = "pc/windows.rs")]
#[cfg_attr(unix, path = "pc/unix.rs")]
mod system;

pub use system::*;

use iced::{Point, Rectangle, Size};

/// Where a window that would be at `at` goes instead, when no screen shows enough of its title to
/// drag it.
pub fn back_on_screen(at: Point, size: Size, screens: &[Rectangle]) -> Option<Point> {
    let title = Rectangle::new(at, Size::new(size.width, 32.0));
    let seen = |screen: &Rectangle| {
        screen.intersection(&title).is_some_and(|part| part.width >= 120.0 && part.height >= 16.0)
    };
    if screens.iter().any(seen) {
        return None;
    }
    let first = screens.first().copied().unwrap_or(Rectangle::new(at, size));
    let middle = |from: f32, room: f32, own: f32| from + ((room - own) / 2.0).max(0.0);
    Some(Point::new(
        middle(first.x, first.width, size.width),
        middle(first.y, first.height, size.height),
    ))
}

#[cfg(test)]
pub mod tests {
    pub use super::system::tests::*;
    use super::*;

    #[test]
    fn a_window_comes_back_when_its_screen_is_gone() {
        let screen = |x, y, width, height| Rectangle { x, y, width, height };
        let (first, left) =
            (screen(0.0, 0.0, 1920.0, 1040.0), screen(-1280.0, 100.0, 1280.0, 984.0));
        let size = Size::new(1000.0, 640.0);
        let back = |x, y, screens: &[Rectangle]| back_on_screen(Point::new(x, y), size, screens);
        assert_eq!(back(-1200.0, 200.0, &[first, left]), None);
        assert_eq!(back(-1200.0, 200.0, &[first]), Some(Point::new(460.0, 200.0)));
        assert_eq!(back(1700.0, 900.0, &[first]), None, "enough is seen to drag it");
        assert!(back(1850.0, 900.0, &[first]).is_some() && back(0.0, -40.0, &[first]).is_some());
    }
}
