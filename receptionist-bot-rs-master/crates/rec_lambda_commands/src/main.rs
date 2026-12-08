// may want to use this to share resources: https://github.com/awslabs/aws-lambda-rust-runtime/blob/797f0ab285fbaafe284f7a0df4cceb2ae0e3d3d4/lambda-http/examples/shared-resources-example.rs
use lambda_http::{
    handler,
    lambda_runtime::{self, Context, Error},
    Body, IntoResponse, Request, RequestExt, Response,
};
use receptionist::{handle_slack_command, SlackEventSignatureVerifier, SlackStateWorkaround};
use slack_morphism::prelude::SlackCommandEvent;
use tokio::sync::OnceCell;
use tracing::{debug, error, warn};

pub static SLACK_CONFIG: OnceCell<SlackStateWorkaround> = OnceCell::const_new();
pub async fn get_or_init_slack_state() -> &'static SlackStateWorkaround {
    SLACK_CONFIG
        .get_or_init(|| async { SlackStateWorkaround::new_from_env() })
        .await
}

#[tokio::main]
async fn main() -> Result<(), lambda_runtime::Error> {
    // You can view the logs emitted by your app in Amazon CloudWatch.
    tracing_subscriber::fmt::init();
    debug!("logger has been set up");

    lambda_runtime::run(handler(commands_api_lambda)).await?;

    Ok(())
}

async fn commands_api_lambda(req: Request, _ctx: Context) -> Result<Response<Body>, Error> {
    if !verify_apig_req_from_slack(&req) {
        return Ok(empty_response(401));
    }

    let command_event = match req.payload::<SlackCommandEvent>() {
        Ok(Some(payload)) => payload,
        Ok(None) => return Ok(empty_response(400)),
        Err(err) => {
            error!("Unable to deserialize request body: {}", err);
            return Ok(empty_response(400));
        }
    };

    let slack_state = get_or_init_slack_state().await;
    let event_finished = handle_slack_command(slack_state, command_event).await;
    Ok(event_finished.1.into_response())
}

fn empty_response(status: u16) -> Response<Body> {
    Response::builder()
        .status(status)
        .body(Body::Empty)
        .expect("static response parts are valid")
}

/// Returns false (after logging why) if the request can't be verified as coming from Slack
pub fn verify_apig_req_from_slack(event: &Request) -> bool {
    let signing_secret = match std::env::var("SLACK_SIGNING_SECRET") {
        Ok(secret) => secret,
        Err(_) => {
            error!("No SLACK_SIGNING_SECRET set in env!");
            return false;
        }
    };

    let headers = event.headers();
    let header_str = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());

    let (timestamp, signature) = match (
        header_str(SlackEventSignatureVerifier::SLACK_SIGNED_TIMESTAMP),
        header_str(SlackEventSignatureVerifier::SLACK_SIGNED_HASH_HEADER),
    ) {
        (Some(timestamp), Some(signature)) => (timestamp, signature),
        _ => {
            warn!("Request is missing Slack signature headers");
            return false;
        }
    };

    let body_as_string = match std::str::from_utf8(event.body().as_ref()) {
        Ok(body) => body,
        Err(_) => {
            warn!("Request body is not valid utf8");
            return false;
        }
    };

    match SlackEventSignatureVerifier::new(&signing_secret).verify(
        signature,
        body_as_string,
        timestamp,
    ) {
        Ok(_) => true,
        Err(err) => {
            warn!("Slack signature verification failed: {}", err);
            false
        }
    }
}
