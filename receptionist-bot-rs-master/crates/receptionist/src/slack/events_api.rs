use super::SlackStateWorkaround;

#[cfg(any(feature = "tempdb", feature = "dynamodb"))]
use crate::database::get_responses_for_listener;
use crate::{
    config::get_or_init_app_config,
    remove_emoji_colons,
    response::{MessageAction, ReceptionistAction, ReceptionistCondition},
    slack::api_calls::reactions_add,
    usergroup_mention_text, MessageHelpers, ReceptionistListener,
};
use axum::{
    extract::Extension,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde_json::{to_value, Value};
use slack_morphism::prelude::*;
use slack_morphism_hyper::SlackClientHyperHttpsConnector;
use std::sync::Arc;
use tracing::{debug, error};

pub const SLACK_RETRY_REASON_HEADER: &str = "x-slack-retry-reason";

/// Slack retries an event if it isn't acknowledged within 3 seconds. A timeout retry means the
/// first delivery is (or was) still being processed, so handling it again would post duplicate
/// replies. Retries for other reasons (e.g. a 5xx) are still processed.
pub fn is_slack_timeout_retry(retry_reason_header: Option<&str>) -> bool {
    retry_reason_header == Some("http_timeout")
}

/// Parse a raw Events API body.
///
/// slack-morphism 0.27 only knows a fixed list of message subtypes and rejects the whole payload
/// for any other. `file_share` is an ordinary human post with an attachment (e.g. a screenshot),
/// so the subtype is dropped and it is handled like a plain message. Any other unknown subtype
/// (`thread_broadcast`, channel conversions, ...) is never a human top-level post, so
/// `Ok(None)` is returned and the event should be acknowledged and ignored.
pub fn parse_slack_push_event(mut payload: Value) -> serde_json::Result<Option<SlackPushEvent>> {
    let subtype = payload
        .pointer("/event/subtype")
        .and_then(Value::as_str)
        .map(str::to_owned);

    if subtype.as_deref() == Some("file_share") {
        if let Some(event) = payload.get_mut("event").and_then(Value::as_object_mut) {
            event.remove("subtype");
        }
    }

    match serde_json::from_value::<SlackPushEvent>(payload) {
        Ok(event) => Ok(Some(event)),
        Err(err) => match subtype {
            Some(subtype) if subtype != "file_share" => {
                debug!("Ignoring message event with unsupported subtype `{subtype}`: {err}");
                Ok(None)
            }
            _ => Err(err),
        },
    }
}

pub async fn axum_handler_slack_events_api(
    Extension(slack_state): Extension<Arc<SlackStateWorkaround>>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let retry_reason = headers
        .get(SLACK_RETRY_REASON_HEADER)
        .and_then(|value| value.to_str().ok());
    if is_slack_timeout_retry(retry_reason) {
        return (StatusCode::OK, Json(Value::default()));
    }

    match parse_slack_push_event(payload) {
        Ok(Some(event)) => {
            let response = handle_slack_event(&*slack_state, event).await;
            (response.0, Json(response.1))
        }
        Ok(None) => (StatusCode::OK, Json(Value::default())),
        Err(err) => {
            error!("Unable to deserialize slack event: {}", err);
            (StatusCode::BAD_REQUEST, Json(Value::default()))
        }
    }
}

pub async fn handle_slack_event(
    slack_state: &SlackStateWorkaround,
    payload: SlackPushEvent,
) -> (StatusCode, Value) {
    match payload {
        SlackPushEvent::EventCallback(event_req) => {
            let response_body =
                process_event_callback_for_receptionist(event_req, slack_state).await;
            (StatusCode::OK, response_body)
        }
        SlackPushEvent::UrlVerification(url_verify_req) => {
            (StatusCode::OK, to_value(url_verify_req).unwrap())
        }
        SlackPushEvent::AppRateLimited(rate_limit_req) => {
            // TODO: handle rate limits
            (StatusCode::OK, to_value(rate_limit_req).unwrap())
        }
    }
}

pub async fn process_event_callback_for_receptionist(
    event_req: SlackPushEventCallback,
    slack_client: &SlackStateWorkaround,
) -> Value {
    let default_event_response = Value::default();

    let event = match event_req.event {
        SlackEventCallbackBody::Message(event) => event,
        other => {
            debug!("Ignoring unsupported event type: {:?}", other);
            return default_event_response;
        }
    };

    if !event.is_human_top_level_post() {
        return default_event_response;
    }

    // messages without text (e.g. some file shares or attachments) can't match a condition
    let message_content = match event.content.as_ref().and_then(|c| c.text.as_ref()) {
        Some(text) => text.to_owned(),
        None => return default_event_response,
    };

    let event_channel_id = match &event.origin.channel {
        Some(channel) => channel.to_owned(),
        None => return default_event_response,
    };

    let responses_for_channel_id =
        match get_responses_for_listener(ReceptionistListener::SlackChannel {
            channel_id: event_channel_id.to_string(),
        })
        .await
        {
            Ok(responses) => responses,
            Err(err) => {
                error!(
                    "Unable to get responses for channel {}: {}",
                    event_channel_id, err
                );
                return default_event_response;
            }
        };

    let slack_session = slack_client.open_session();

    for rec_response in responses_for_channel_id.iter().filter(|r| {
        r.triggers
            .iter()
            .any(|t_type| matches!(t_type, ReceptionistCondition::ForMessage(_)))
    }) {
        if rec_response.check_for_match(&message_content) {
            for action in &rec_response.actions {
                match action {
                    ReceptionistAction::ForMessage(message_action) => {
                        run_message_action(
                            &slack_session,
                            message_action,
                            &event_channel_id,
                            &event.origin.ts,
                        )
                        .await
                    }
                }
            }
        }
    }

    default_event_response
}

/// Runs a single action for a matched message. Failures are logged so one failing action
/// doesn't prevent the remaining actions from running.
async fn run_message_action(
    slack_session: &SlackClientSession<'_, SlackClientHyperHttpsConnector>,
    message_action: &MessageAction,
    channel_id: &SlackChannelId,
    message_ts: &SlackTs,
) {
    match message_action {
        MessageAction::AttachEmoji(name) => {
            // reactions.add expects the bare emoji name, but users often type `:emoji:`
            if let Err(slack_err) = reactions_add(
                slack_session,
                &channel_id.to_string(),
                message_ts.as_ref(),
                &remove_emoji_colons(name),
            )
            .await
            {
                error!("Error adding reaction: {}", slack_err);
            }
        }
        MessageAction::ThreadedMessage(msg) => {
            if let Err(slack_err) = slack_session
                .chat_post_message(
                    &SlackApiChatPostMessageRequest::new(
                        channel_id.to_owned(),
                        SlackMessageContent::new().with_text(msg.to_owned()),
                    )
                    .with_thread_ts(message_ts.to_owned()),
                )
                .await
            {
                error!("Error posting to thread: {}", slack_err);
            }
        }
        MessageAction::ChannelMessage(msg) => {
            if let Err(slack_err) = slack_session
                .chat_post_message(&SlackApiChatPostMessageRequest::new(
                    channel_id.to_owned(),
                    SlackMessageContent::new().with_text(msg.to_owned()),
                ))
                .await
            {
                error!("Error posting to channel: {}", slack_err);
            }
        }
        MessageAction::TagUsergroupInThread { usergroup, message } => {
            if let Err(slack_err) = slack_session
                .chat_post_message(
                    &SlackApiChatPostMessageRequest::new(
                        channel_id.to_owned(),
                        SlackMessageContent::new()
                            .with_text(usergroup_mention_text(usergroup, message)),
                    )
                    .with_thread_ts(message_ts.to_owned())
                    // turns `@handle` into a real user group mention
                    .with_link_names(true),
                )
                .await
            {
                error!(
                    "Error tagging user group `{}` in thread: {}",
                    usergroup, slack_err
                );
            }
        }
        MessageAction::MsgOncallInThread {
            escalation_policy_id,
            message,
        } => {
            let pd = match &get_or_init_app_config().await.pagerduty_config {
                Some(pd) => pd,
                None => {
                    error!("No pagerduty token configured, unable to tag user in thread");
                    return;
                }
            };

            let oncalls_list = match pd.get_oncalls(escalation_policy_id.to_owned()).await {
                Ok(list) => list,
                Err(err) => {
                    error!(
                        "Error fetching oncalls from pd for escalation policy {} - {}",
                        escalation_policy_id, err
                    );
                    return;
                }
            };

            let pd_user = match oncalls_list.oncalls.first() {
                Some(oncall) => &oncall.user,
                None => {
                    error!(
                        "No oncall found for escalation policy {}",
                        escalation_policy_id
                    );
                    return;
                }
            };

            let slack_profile = match slack_session
                .users_lookup_by_email(&SlackApiUsersLookupByEmailRequest::new(
                    pd_user.email.clone().into(),
                ))
                .await
            {
                Ok(profile) => profile,
                Err(slack_err) => {
                    error!("Unable to get slack profile for PD user - {}", slack_err);
                    return;
                }
            };

            if let Err(slack_err) = slack_session
                .chat_post_message(
                    &SlackApiChatPostMessageRequest::new(
                        channel_id.to_owned(),
                        SlackMessageContent::new()
                            .with_text(format!("<@{}> - {message}", slack_profile.user.id)),
                    )
                    .with_thread_ts(message_ts.to_owned()),
                )
                .await
            {
                error!("Error posting to thread: {}", slack_err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message_payload(extra: Value) -> Value {
        let mut event = json!({
            "type": "message", "channel": "C1", "user": "U1", "text": "help pls", "ts": "1.2"
        });
        event
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({
            "type": "event_callback", "team_id": "T1", "api_app_id": "A1",
            "event_id": "Ev1", "event_time": 1, "event": event
        })
    }

    fn parse_message(extra: Value) -> Option<SlackMessageEvent> {
        match parse_slack_push_event(message_payload(extra)).unwrap()? {
            SlackPushEvent::EventCallback(callback) => match callback.event {
                SlackEventCallbackBody::Message(message) => Some(message),
                other => panic!("unexpected event {:?}", other),
            },
            other => panic!("unexpected push event {:?}", other),
        }
    }

    #[test]
    fn plain_human_post_is_triaged() {
        assert!(parse_message(json!({})).unwrap().is_human_top_level_post());
    }

    #[test]
    fn file_share_post_is_parsed_and_triaged() {
        let message = parse_message(json!({"subtype": "file_share"})).unwrap();
        assert!(message.is_human_top_level_post());
        assert_eq!(message.content.unwrap().text.unwrap(), "help pls");
    }

    #[test]
    fn system_bot_and_thread_messages_are_not_triaged() {
        for extra in [
            json!({"subtype": "channel_join"}),
            json!({"subtype": "channel_topic"}),
            json!({"bot_id": "B1"}),
            json!({"thread_ts": "1.1"}),
        ] {
            let message = parse_message(extra.clone()).unwrap();
            assert!(!message.is_human_top_level_post(), "{extra}");
        }
    }

    #[test]
    fn unknown_subtypes_are_ignored_not_rejected() {
        assert!(parse_message(json!({"subtype": "thread_broadcast"})).is_none());
    }

    #[test]
    fn malformed_payload_is_an_error() {
        assert!(parse_slack_push_event(json!({"type": "nonsense"})).is_err());
    }

    #[test]
    fn only_timeout_retries_are_skipped() {
        assert!(is_slack_timeout_retry(Some("http_timeout")));
        assert!(!is_slack_timeout_retry(Some("http_error")));
        assert!(!is_slack_timeout_retry(None));
    }
}
