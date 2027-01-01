#[path = "../vendor/gpui/src/platform/windows/directx_renderer/recovery.rs"]
mod recovery;

use recovery::Surface;
use std::time::{Duration, Instant};

#[test]
fn failed_resize_drops_once_and_recovers_at_the_same_size() {
    use std::cell::Cell;
    struct Target<'a>(&'a Cell<u32>);
    impl Drop for Target<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = Cell::new(0);
    let mut surface = Surface::new(Target(&drops));
    let size = (1280, 720);
    assert!(surface.resize(size, |_| Err("device removed")).is_err());
    assert!(surface.ready().is_none());
    assert_eq!(drops.get(), 1);
    surface.resize::<()>(size, |_| unreachable!()).unwrap();
    let later = Instant::now() + Duration::from_secs(1);
    assert!(
        surface
            .recover::<()>(later, |w, h| {
                assert_eq!((w, h), size);
                Ok(Target(&drops))
            })
            .unwrap()
    );
    assert!(surface.ready().is_some());
    assert!(!surface.recover::<()>(later, |_, _| unreachable!()).unwrap());
    drop(surface);
    assert_eq!(drops.get(), 2);
}

#[test]
fn failed_rebuild_throttles_retries_and_uses_latest_size() {
    let mut surface = Surface::new(1);
    let now = Instant::now();
    surface.invalidate(now);
    assert!(surface.recover(now, |_, _| Err("still lost")).is_err());
    assert!(!surface.recover::<()>(now, |_, _| unreachable!()).unwrap());
    for width in 1000..=1500 {
        surface
            .resize::<()>((width, 900), |_| unreachable!())
            .unwrap();
        assert!(surface.ready().is_none());
    }
    assert!(
        surface
            .recover::<()>(now + Duration::from_secs(1), |w, h| {
                assert_eq!((w, h), (1500, 900));
                Ok(2)
            })
            .unwrap()
    );
    assert_eq!(surface.ready(), Some(&mut 2));
}

#[test]
fn replacement_device_can_recover_immediately_during_backoff() {
    let mut surface = Surface::new(0);
    surface
        .resize((1920, 1080), |n| {
            *n += 1;
            Ok::<_, ()>(())
        })
        .unwrap();
    surface
        .resize::<()>((1920, 1080), |_| unreachable!())
        .unwrap();
    assert_eq!(surface.ready(), Some(&mut 1));
    assert!(surface.resize((800, 600), |_| Err(())).is_err());
    let now = Instant::now();
    surface.invalidate(now);
    assert!(
        surface
            .recover::<()>(now, |w, h| {
                assert_eq!((w, h), (800, 600));
                Ok(3)
            })
            .unwrap()
    );
}
