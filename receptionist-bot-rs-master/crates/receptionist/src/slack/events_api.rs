use super::SlackStateWorkaround;

#[cfg(any(feature = "tempdb", feature = "dynamodb"))]
use crate::database::get_responses_for_listener;
use crate::{
    config::get_or_init_app_config,
    remove_emoji_colons,
    response::{MessageAction, ReceptionistAction, ReceptionistCondition},
    slack::api_calls::reactions_add,
    MessageHelpers, ReceptionistListener,
};
use axum::{extract::Extension, http::StatusCode, response::IntoResponse, Json};
use serde_json::{to_value, Value};
use slack_morphism::prelude::*;
use slack_morphism_hyper::SlackClientHyperHttpsConnector;
use std::sync::Arc;
use tracing::{debug, error};

pub async fn axum_handler_slack_events_api(
    Extension(slack_state): Extension<Arc<SlackStateWorkaround>>,
    Json(payload): Json<SlackPushEvent>,
) -> impl IntoResponse {
    let response = handle_slack_event(&*slack_state, payload).await;
    (response.0, Json(response.1))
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

    if event.is_bot_message() || event.is_hidden() || event.is_threaded() {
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
