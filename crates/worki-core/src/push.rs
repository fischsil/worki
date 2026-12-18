use crate::service::ProjectService;
use crate::Result;

/// Browsers' Web Push subscriptions, as `PushSubscription.toJSON()` gave them.
const PUSH_SUBSCRIPTIONS_KEY: &str = "pushSubscriptions";

impl ProjectService {
    pub fn push_subscriptions(&self) -> Result<Vec<serde_json::Value>> {
        Ok(self
            .store
            .get_setting(PUSH_SUBSCRIPTIONS_KEY)?
            .unwrap_or_default())
    }

    pub fn set_push_subscriptions(&self, subscriptions: &[serde_json::Value]) -> Result<()> {
        self.store
            .set_setting(PUSH_SUBSCRIPTIONS_KEY, &subscriptions)
    }
}
