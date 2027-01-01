// TermViAI patch for GPUI 0.2.2. A failed resize invalidates the entire surface.
use std::time::{Duration, Instant};

const RETRY_DELAY: Duration = Duration::from_millis(250);

pub(super) struct Surface<T> {
    size: (u32, u32),
    state: State<T>,
}

enum State<T> {
    Ready(T),
    RetryAt(Instant),
}

impl<T> Surface<T> {
    pub(super) fn new(renderer: T) -> Self {
        Self {
            size: (1, 1),
            state: State::Ready(renderer),
        }
    }

    pub(super) fn ready(&mut self) -> Option<&mut T> {
        match &mut self.state {
            State::Ready(renderer) => Some(renderer),
            State::RetryAt(_) => None,
        }
    }

    pub(super) fn invalidate(&mut self, retry_at: Instant) {
        self.state = State::RetryAt(retry_at);
    }

    pub(super) fn resize<E>(
        &mut self,
        size: (u32, u32),
        resize: impl FnOnce(&mut T) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.size == size {
            return Ok(());
        }
        // While waiting for a new device, only retain the latest requested size.
        self.size = size;
        if let Some(renderer) = self.ready() {
            if let Err(error) = resize(renderer) {
                self.invalidate(Instant::now() + RETRY_DELAY);
                return Err(error);
            }
        }
        Ok(())
    }

    // Returns true exactly once per successful recovery, to force a fresh scene.
    pub(super) fn recover<E>(
        &mut self,
        now: Instant,
        create: impl FnOnce(u32, u32) -> Result<T, E>,
    ) -> Result<bool, E> {
        let State::RetryAt(deadline) = self.state else {
            return Ok(false);
        };
        if now < deadline {
            return Ok(false);
        }
        self.state = State::RetryAt(now + RETRY_DELAY);
        self.state = State::Ready(create(self.size.0, self.size.1)?);
        Ok(true)
    }
}
