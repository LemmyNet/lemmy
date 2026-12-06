use chrono::Utc;
use std::{cmp::min, sync::LazyLock};

cfg_select! {
  feature = "full" => {
    pub mod cache_header;
    pub mod rate_limit;
    pub mod response;
    pub mod settings;
    pub mod utils;
  }
  _ => {}
}

pub mod error;
use std::time::Duration;

pub type ConnectionId = usize;

pub static VERSION: LazyLock<String> = LazyLock::new(version);

pub const REQWEST_TIMEOUT: Duration = Duration::from_secs(10);

// TODO: use from_days once stabilized
// https://github.com/rust-lang/rust/issues/120301
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const CACHE_DURATION_LONG: Duration = Duration::from_secs(60);

const CACHE_DURATION_SHORT: Duration = Duration::from_secs(1);

pub const MAX_COMMENT_DEPTH_LIMIT: usize = 50;

/// Doing DB transactions of bigger batches than this tend to cause seq scans.
pub const DB_BATCH_SIZE: i64 = 1000;

fn version() -> String {
  let pkg_version = env!("CARGO_PKG_VERSION");
  if cfg!(debug_assertions) {
    // For debug simply use the version from Cargo.toml. We can't use git_version here
    // because it would cause a rebuild if any file in the repo is changed.
    pkg_version.to_string()
  } else {
    // Event cron means its a nightly build
    // https://woodpecker-ci.org/docs/usage/environment
    if option_env!("CI_PIPELINE_EVENT") == Some("cron") {
      let main_version = pkg_version.split("-").next().unwrap_or(pkg_version);
      format!("{main_version}-nightly-{}", Utc::now().date_naive())
    } else {
      // For actual release builds use git binary for detailed version information.
      git_version::git_version!(
        args = ["--tags", "--dirty=-modified"],
        fallback = pkg_version
      )
      .to_string()
    }
  }
}

#[macro_export]
macro_rules! location_info {
  () => {
    format!(
      "None value at {}:{}, column {}",
      file!(),
      line!(),
      column!()
    )
  };
}

cfg_select! {
  feature = "full" => {
    use moka::future::Cache;
    use serde_json::Value;
    use std::{fmt::Debug, hash::Hash};

    /// Only include a basic context to save space and bandwidth. The main context is hosted
    /// statically on join-lemmy.org. Include activitystreams explicitly for better compat, but
    /// this could theoretically also be moved.
    pub static FEDERATION_CONTEXT: LazyLock<Value> = LazyLock::new(|| {
      Value::Array(vec![
        Value::String("https://join-lemmy.org/context.json".to_string()),
        Value::String("https://www.w3.org/ns/activitystreams".to_string()),
      ])
    });

    /// tokio::spawn, but accepts a future that may fail and also
    /// * logs errors
    /// * attaches the spawned task to the tracing span of the caller for better logging
    pub fn spawn_try_task(
      task: impl futures::Future<Output = Result<(), error::LemmyError>> + Send + 'static,
    ) {
      use tracing::Instrument;
      tokio::spawn(
        async {
          if let Err(e) = task.await {
            tracing::warn!("error in spawn: {e}");
          }
        }
        .in_current_span(), /* this makes sure the inner tracing gets the same context as where
                             * spawn was called */
      );
    }

    fn cache_duration(ttl: Duration) -> Duration {
      let is_debug = cfg!(debug_assertions);
      let is_disabled = std::env::var("LEMMY_DISABLE_CACHING").is_ok();
      if is_debug || is_disabled {
        Duration::from_secs(0)
      } else {
        ttl
      }
    }

    /// Cache a value in-memory for short interval (mainly used for API)
    pub fn build_short_cache<K, V>() -> Cache<K, V>
    where
      K: Debug + Eq + Hash + Send + Sync + 'static,
      V: Debug + Clone + Send + Sync + 'static,
    {
      Cache::<K, V>::builder()
        .max_capacity(1)
        .time_to_live(cache_duration(CACHE_DURATION_SHORT))
        .build()
    }

    /// Cache a value in-memory for short interval (mainly used for federation)
    pub fn build_long_cache<K, V>() -> Cache<K, V>
    where
      K: Debug + Eq + Hash + Send + Sync + 'static,
      V: Debug + Clone + Send + Sync + 'static,
    {
      Cache::<K, V>::builder()
        .max_capacity(1)
        .time_to_live(cache_duration(CACHE_DURATION_LONG))
        .build()
    }

    pub type CacheLock<T> = std::sync::LazyLock<Cache<(), T>>;
  }
  _ => {}
}

/// Calculate how long to sleep until next federation send based on how many
/// retries have already happened. Uses exponential backoff with maximum of one day. The first
/// error is ignored.
pub fn federate_retry_sleep_duration(retry_count: i32) -> Duration {
  debug_assert!(retry_count != 0);
  if retry_count == 1 {
    return Duration::from_secs(0);
  }
  let retry_count = retry_count - 1;
  let pow = 1.25_f64.powf(retry_count.into());
  let pow = Duration::try_from_secs_f64(pow).unwrap_or(DAY);
  min(DAY, pow)
}

#[cfg(test)]
pub(crate) mod tests {
  use super::*;

  #[test]
  fn test_federate_retry_sleep_duration() {
    assert_eq!(Duration::from_secs(0), federate_retry_sleep_duration(1));
    assert_eq!(
      Duration::new(1, 250000000),
      federate_retry_sleep_duration(2)
    );
    assert_eq!(
      Duration::new(2, 441406250),
      federate_retry_sleep_duration(5)
    );
    assert_eq!(DAY, federate_retry_sleep_duration(100));
  }
}
