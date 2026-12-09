use crate::{new_manager_view, MetaForManagerView};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use slack_morphism::prelude::*;
use slack_morphism_hyper::{
    SlackClientHyperConnector, SlackClientHyperHttpsConnector, SlackHyperClient,
};
use std::{collections::HashMap, env, sync::Arc};

/// Helper for slack token->client persistence
pub struct SlackStateWorkaround {
    slack_client: SlackHyperClient,
    bot_token: SlackApiToken,
}

impl SlackStateWorkaround {
    pub fn new_from_env() -> Self {
        SlackStateWorkaround {
            bot_token: SlackApiToken::new(
                std::env::var("SLACK_BOT_TOKEN")
                    .unwrap_or_else(|_| "<no_token_provided>".to_string())
                    .into(),
            ),
            slack_client: SlackClient::new(SlackClientHyperConnector::new()),
        }
    }

    pub fn open_session(&self) -> SlackClientSession<SlackClientHyperHttpsConnector> {
        self.slack_client.open_session(&self.bot_token)
    }

    pub async fn update_manager_modal_view(
        &self,
        view_id: SlackViewId,
        private_metadata: &MetaForManagerView,
    ) -> Result<()> {
        let view_update_request =
            SlackApiViewsUpdateRequest::new(new_manager_view(private_metadata).await)
                .with_view_id(view_id);

        self.open_session()
            .views_update(&view_update_request)
            .await
            .map_err(|slack_err| {
                anyhow!(
                    "Error updating existing view with meta. Error: {} | Meta: {:?}",
                    slack_err,
                    &private_metadata
                )
            })?;

        Ok(())
    }
}

pub fn setup_slack() -> Arc<SlackStateWorkaround> {
    // SETUP SHARED SLACK CLIENT
    let slack_bot_token = SlackApiToken::new(
        env::var("SLACK_BOT_TOKEN")
            .unwrap_or_else(|_| "<no_token_provided".to_string())
            .into(),
    );
    let slack_client = SlackClient::new(SlackClientHyperConnector::new());

    Arc::new(SlackStateWorkaround {
        bot_token: slack_bot_token,
        slack_client,
    })
}

/// Attributes to describe an incoming message event
pub trait MessageHelpers {
    fn is_bot_message(&self) -> bool {
        false
    }

    fn is_threaded(&self) -> bool {
        false
    }

    fn is_hidden(&self) -> bool {
        false
    }

    /// A new top-level message typed by a person: not a bot, not a thread reply, and not a
    /// system message like "X has joined the channel" or a topic change (those have a subtype).
    fn is_human_top_level_post(&self) -> bool {
        false
    }
}

impl MessageHelpers for SlackMessageEvent {
    fn is_bot_message(&self) -> bool {
        matches!(self.subtype, Some(SlackMessageEventType::BotMessage))
            || self.sender.bot_id.is_some()
    }

    fn is_threaded(&self) -> bool {
        self.origin.thread_ts.is_some()
    }

    fn is_hidden(&self) -> bool {
        self.hidden.is_some()
    }

    fn is_human_top_level_post(&self) -> bool {
        self.subtype.is_none() && !self.is_bot_message() && !self.is_hidden() && !self.is_threaded()
    }
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "response_action", rename_all = "snake_case")]
pub enum SlackResponseAction {
    /// HashMap<SlackBlockId -> error_message>
    Errors { errors: HashMap<String, String> },
    // Update,
}

impl SlackResponseAction {
    pub fn from_validation_errors(errors: Vec<SlackBlockValidationError>) -> Self {
        let mut error_map: HashMap<String, String> = HashMap::new();

        for e in errors {
            error_map.insert(e.block_id.to_string(), e.error_message);
        }

        SlackResponseAction::Errors { errors: error_map }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct SlackBlockValidationError {
    pub block_id: SlackBlockId,
    pub error_message: String,
}

/// # Examples
/// ```rust
/// use receptionist::remove_emoji_colons;
/// assert_eq!("rust", remove_emoji_colons(":rust:"));
/// assert_eq!("rust", remove_emoji_colons("rust"))
/// ```
pub fn remove_emoji_colons(emoji_name: &str) -> String {
    emoji_name.replace(":", "")
}

/// # Examples
/// ```rust
/// use receptionist::add_emoji_colons;
/// assert_eq!(":rust:", add_emoji_colons(":rust:"));
/// assert_eq!(":rust:", add_emoji_colons(":rust"));
/// assert_eq!(":rust:", add_emoji_colons("rust:"));
/// assert_eq!(":rust:", add_emoji_colons("rust"));
/// ```
pub fn add_emoji_colons(emoji_name: &str) -> String {
    match emoji_name.as_bytes() {
        [b':', .., b':'] => emoji_name.to_string(),
        [b':', ..] => format!("{emoji_name}:"),
        [.., b':'] => format!(":{emoji_name}"),
        [..] => format!(":{emoji_name}:"),
    }
}

/// Text that mentions a Slack user group by handle. Must be posted with `link_names` enabled,
/// which makes Slack turn `@handle` into a real user group mention.
/// # Examples
/// ```rust
/// use receptionist::usergroup_mention_text;
/// assert_eq!("@batman please triage", usergroup_mention_text("@batman", "please triage"));
/// assert_eq!("@batman", usergroup_mention_text(" batman ", ""));
/// ```
pub fn usergroup_mention_text(usergroup_handle: &str, message: &str) -> String {
    let handle = normalize_usergroup_handle(usergroup_handle);
    let message = message.trim();
    if message.is_empty() {
        format!("@{handle}")
    } else {
        format!("@{handle} {message}")
    }
}

/// `@batman` and ` batman ` are both stored/used as `batman`
pub fn normalize_usergroup_handle(usergroup_handle: &str) -> &str {
    usergroup_handle.trim().trim_start_matches('@')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_remove_emoji_colons() {
        assert_eq!("rust", remove_emoji_colons(":rust:"));
        assert_eq!("rust", remove_emoji_colons("rust"))
    }

    #[test]
    fn test_add_emoji_colons() {
        assert_eq!(":rust:", add_emoji_colons(":rust:"));
        assert_eq!(":rust:", add_emoji_colons(":rust"));
        assert_eq!(":rust:", add_emoji_colons("rust:"));
        assert_eq!(":rust:", add_emoji_colons("rust"));
    }
}
