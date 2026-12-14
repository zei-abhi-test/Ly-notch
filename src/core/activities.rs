use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityStatus {
    Running,
    NeedsAttention,
    Success,
    Error,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveActivityPayload {
    pub id: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub status: ActivityStatus,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub ttl_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveActivity {
    pub id: String,
    pub app: String,
    pub title: String,
    pub subtitle: String,
    pub status: ActivityStatus,
    pub progress: Option<f32>,
    pub accent: Option<String>,
    pub expires_at_ms: Option<u64>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ScriptOutputPayload {
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub urgent: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ActivityQueue {
    pub items: Vec<LiveActivity>,
}

impl ActivityQueue {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Insert or update a live activity by `payload.id`.
    ///
    /// - If `payload.status == ActivityStatus::Dismiss`, immediately remove any matching `id`
    ///   and do not insert.
    /// - Otherwise clamp `progress` (when `Some`) to `[0.0, 1.0]`, compute
    ///   `expires_at_ms = payload.ttl_ms.map(|ttl| now_ms.saturating_add(ttl))`,
    ///   and set `updated_at_ms = now_ms`.
    pub fn upsert(&mut self, payload: LiveActivityPayload, now_ms: u64) {
        let _ = (payload, now_ms);
        todo!("Implement Live Activity upsert and dismiss handling")
    }

    /// Remove all activities whose `expires_at_ms` is `Some(exp)` with `exp <= now_ms`.
    ///
    /// Returns `true` if at least one activity was removed.
    pub fn purge_expired(&mut self, now_ms: u64) -> bool {
        let _ = now_ms;
        todo!("Implement TTL expiration pruning for ActivityQueue")
    }

    /// Select the highest-priority active activity.
    ///
    /// Priority order: `NeedsAttention > Error > Running > Success`.
    /// Tie-break equal priorities by most recent `updated_at_ms`.
    pub fn active_primary(&self) -> Option<&LiveActivity> {
        todo!("Implement priority selection for concurrent Live Activities")
    }

    /// Return milliseconds until the earliest pending expiration (`expires_at_ms > now_ms`),
    /// or `0` if an item is already expired, or `None` if no items have a TTL.
    pub fn next_expiry_ms(&self, now_ms: u64) -> Option<u64> {
        let _ = now_ms;
        todo!("Implement next TTL deadline calculation")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_payload(id: &str, status: ActivityStatus, ttl_ms: Option<u64>) -> LiveActivityPayload {
        LiveActivityPayload {
            id: id.to_string(),
            app: "TestApp".to_string(),
            title: format!("Task {id}"),
            subtitle: String::new(),
            status,
            progress: Some(0.5),
            accent: None,
            ttl_ms,
        }
    }

    #[test]
    fn upsert_updates_in_place_and_dismiss_removes_immediately() {
        let mut q = ActivityQueue::default();
        q.upsert(make_payload("build", ActivityStatus::Running, Some(5000)), 100);
        assert_eq!(q.len(), 1);

        q.upsert(make_payload("build", ActivityStatus::Success, Some(1000)), 200);
        assert_eq!(q.len(), 1);
        assert_eq!(q.active_primary().unwrap().status, ActivityStatus::Success);

        q.upsert(make_payload("build", ActivityStatus::Dismiss, None), 300);
        assert!(q.is_empty());
        assert!(q.active_primary().is_none());
    }

    #[test]
    fn priority_orders_attention_above_error_running_success() {
        let mut q = ActivityQueue::default();
        q.upsert(make_payload("s", ActivityStatus::Success, None), 10);
        q.upsert(make_payload("r", ActivityStatus::Running, None), 20);
        q.upsert(make_payload("e", ActivityStatus::Error, None), 30);
        assert_eq!(q.active_primary().unwrap().id, "e");

        q.upsert(make_payload("a", ActivityStatus::NeedsAttention, None), 15);
        assert_eq!(q.active_primary().unwrap().id, "a");
    }

    #[test]
    fn ttl_purge_removes_expired_entries_and_computes_next_deadline() {
        let mut q = ActivityQueue::default();
        q.upsert(make_payload("short", ActivityStatus::Running, Some(500)), 1000);
        q.upsert(make_payload("long", ActivityStatus::Running, Some(2000)), 1000);

        assert_eq!(q.next_expiry_ms(1200), Some(300));
        assert!(!q.purge_expired(1499));
        assert_eq!(q.len(), 2);

        assert!(q.purge_expired(1500));
        assert_eq!(q.len(), 1);
        assert_eq!(q.active_primary().unwrap().id, "long");
        assert_eq!(q.next_expiry_ms(1500), Some(1500));
    }
}
