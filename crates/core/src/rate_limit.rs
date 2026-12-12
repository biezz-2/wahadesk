use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use thiserror::Error;

/// Default outbound limit per account per minute (FR-023).
pub const DEFAULT_MAX_MESSAGES_PER_MINUTE: usize = 10;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RateLimitError {
    #[error("Batas kirim tercapai ({limit} pesan/menit per akun). Tunggu {retry_after_secs} detik sebelum mengirim lagi.")]
    LimitExceeded { limit: usize, retry_after_secs: u64 },
}

/// Client-side anti-abuse outbound rate limiter (FR-023).
#[derive(Debug)]
pub struct OutboundRateLimiter {
    max_per_window: usize,
    window: Duration,
    history: HashMap<String, VecDeque<Instant>>,
}

impl Default for OutboundRateLimiter {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_MESSAGES_PER_MINUTE, Duration::from_secs(60))
    }
}

impl OutboundRateLimiter {
    pub fn new(max_per_window: usize, window: Duration) -> Self {
        Self {
            max_per_window: max_per_window.max(1),
            window,
            history: HashMap::new(),
        }
    }

    pub fn set_limit(&mut self, max_per_window: usize) {
        self.max_per_window = max_per_window.max(1);
    }

    pub fn limit(&self) -> usize {
        self.max_per_window
    }

    /// Checks and records an outbound send attempt for `account_id`.
    pub fn check_and_record(&mut self, account_id: &str) -> Result<usize, RateLimitError> {
        self.check_and_record_at(account_id, Instant::now())
    }

    pub fn check_and_record_at(
        &mut self,
        account_id: &str,
        now: Instant,
    ) -> Result<usize, RateLimitError> {
        let queue = self.history.entry(account_id.to_string()).or_default();
        while let Some(&front) = queue.front() {
            if now.saturating_duration_since(front) >= self.window {
                queue.pop_front();
            } else {
                break;
            }
        }

        if queue.len() >= self.max_per_window {
            let oldest = *queue.front().unwrap();
            let elapsed = now.saturating_duration_since(oldest);
            let remaining = self.window.saturating_sub(elapsed);
            return Err(RateLimitError::LimitExceeded {
                limit: self.max_per_window,
                retry_after_secs: remaining.as_secs().max(1),
            });
        }

        queue.push_back(now);
        Ok(self.max_per_window - queue.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eleventh_message_within_one_minute_is_held_back() {
        let mut limiter = OutboundRateLimiter::default();
        let start = Instant::now();

        for i in 0..10 {
            let rem = limiter
                .check_and_record_at("acc-1", start + Duration::from_secs(i))
                .expect("pesan 1..=10 harus lolos");
            assert_eq!(rem, 9 - i as usize);
        }

        // Pesan ke-11 dalam semenit ditahan (Bagian 9 acceptance test)
        let err = limiter
            .check_and_record_at("acc-1", start + Duration::from_secs(15))
            .unwrap_err();
        assert!(matches!(
            err,
            RateLimitError::LimitExceeded { limit: 10, .. }
        ));

        // Akun berbeda tidak terpengaruh
        assert!(limiter
            .check_and_record_at("acc-2", start + Duration::from_secs(15))
            .is_ok());

        // Setelah 60 detik berlalu, slot terbuka kembali
        assert!(limiter
            .check_and_record_at("acc-1", start + Duration::from_secs(61))
            .is_ok());
    }
}
