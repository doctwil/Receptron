# receptionist-bot-rs

Slack bot for self-servicing automation of common or predictable tasks.


- [How to deploy to AWS as a Server using Terraform](#deployment-to-aws-as-a-standalone-server)
- [How to deploy to AWS as Serverless Functions using Terraform](#deployment-to-aws-as-lambda-functions--api-gateway)
- [Testing/Developing the bot in my local environment (with or without docker)](#local-development)
- [Setting up the Slack App](#creating-the-slack-apps-permissions-urls-slash-commands-etc)
- [Supported Features](#supported-features)
- [Known Bugs & Limitations](#known-bugs--limitations)
- [Special Thanks & Shoutouts](#special-thanks--shoutouts)
- [ARCHITECTURE.md](./ARCHITECTURE.md)

<img src=./manager.png width="450px" >

## Local Development
### Prerequisites
- ngrok
- docker (optional, used for simple spinup of local development with dynamodb)

There are two modes of local development: Docker-Compose w/DynamoDB vs. Cargo (temporary DB us)

#### Step 1 - Setup `.env` File
```
  SLACK_BOT_TOKEN=<xoxb-1234567>
  SLACK_SIGNING_SECRET=<slack-signing-secret>
  PAGERDUTY_TOKEN=<api_token> (Optional)
```

#### Step 2 - Start the bot (either with docker or cargo)
- To use dynamoDB & docker, run `docker compose up --build`
- To use a hashmap as a temporary database and test without docker `cargo run --bin receptionist_server --features="tempdb, ansi" --no-default-features`


#### Step 3 - Start ngrok and connect Slack to it 
1. In a new Terminal, at the ngrok installation directory: `ngrok http 3000` or `./ngrok http --region=us --hostname=<custom_name>.ngrok.io 3000`
2. Get the https url from ngrok and replace all instances of `<MY_BOT_URL_HERE>` in the `./manifest.yml`
3. Paste the updated `manifest` in your Slack App @ https://api.slack.com/apps - ([Setting up the Slack App](#creating-the-slack-apps-permissions-urls-slash-commands-etc))
4. It may ask you to verify the Event Subscription URL, if your local bot is running this check should pass.


### Deployment to AWS as a standalone server
This repo contains a basic deployment setup striving for the cheapest possible server hosted application on AWS.

With Rust, the resource usage is so low that it can run at high throughput on the smallest & cheapest ec2 instance (t4g.nano) with plenty of headroom.

### Prerequisites
- awscli v2 installed
- terraform installed
- docker installed & running

#### Step 1 - Setup Secrets (already added to `.gitignore`)
1. Create a `./secrets` directory (this whole directory and sub files are already added to `.gitignore`)
2. Create a `./secrets/slack_secret` file that only contains your slack signing secret
3. Create a `./secrets/slack_token` file that only contains your slack bot token (starts with `xoxb-`)
4. Create a `./secrets/pagerduty_token` file that only contains your pagerduty api token (if you don't have one, you will need to comment out some lines in Terraform OR just put a fake token here)


#### Step 2 - Deploy Terraform Remote State Backend
1. `cd terraform_aws/remote-state`
2. `terraform init`
3. `terraform plan`, then `terraform apply` and approve

#### Step 3 - Deploy App with Terraform + Docker + AWScli
**Docker must be running and aws cli (v2) must be installed!**
1. `cd terraform_aws/server`
2. `terraform init`
3. `terraform plan`, then `terraform apply` and approve

#### Step 4 - Create or Update your Bot in Slack
- [Setting up the Slack App](#creating-the-slack-apps-permissions-urls-slash-commands-etc)


### Deployment to AWS as Lambda Functions + API Gateway
If you prefer serverless, we can instead run the app as 3 lambda functions behind API Gateway

With Rust you get the fastest cold starts possible so there is no risk of Slack Trigger IDs timing out.

### Prerequisites
- terraform installed
- docker installed & running

#### Step 1 - Setup Secrets (already added to `.gitignore`)
1. Create a `./secrets` directory (this whole directory and sub files are already added to `.gitignore`)
2. Create a `./secrets/slack_secret` file that only contains your slack signing secret
3. Create a `./secrets/slack_token` file that only contains your slack bot token (starts with `xoxb-`)
4. Create a `./secrets/pagerduty_token` file that only contains your pagerduty api token (if you don't have one, you will need to comment out some lines in Terraform OR just put a fake token here)

#### Step 2 - Ensure lambda target is installed
1. `rustup target add aarch64-unknown-linux-musl`
2. (if on MacOS, you will need `musl-gcc`) `brew install filosottile/musl-cross/musl-cross`

#### Step 3 - Cross Compile Lambdas for Graviton2
1. Ensure docker is running `docker -v`
2. `cargo xtask build-lambda-all`
   1. This will build lambda packages in release mode inside a docker image, copy the binaries to the terraform directory, then rename the binaries to `bootstrap` which is required for AWS Lambdas using a custom runtime

#### Step 4 - Deploy Terraform Remote State Backend
1. `cd terraform_aws/remote-state`
2. `terraform init`
3. `terraform plan`, then `terraform apply` and approve

#### Step 5 - Deploy App with Terraform
1. `cd terraform_aws/serverless`
2. `terraform init`
3. `terraform plan`, then `terraform apply` and approve

#### Step 5 - Create or Update your Bot in Slack
- [Setting up the Slack App](#creating-the-slack-apps-permissions-urls-slash-commands-etc)

## To remove a Terraform deployment
1. change directory to the terraform deployment you want to remove (remove the `remote-state` deployment last!)
   1. `cd terraform_aws/<serverless|server|remote-state>`
2. `terraform apply -destroy`


## Creating the Slack App & Permissions, URLs, Slash Commands, etc.
The Receptionist bot's Slack configuration is in a single `./manifest.yml` file can be pasted into your Slack App Manifest (either when creating a new app or modifying an existing one). You will just need to replace all instances of `<MY_BOT_URL_HERE>` in the `manifest.yml` with the actual URL of your deployed (or local) application.

# Supported Features

## Events that can trigger a response
| Event Origin             | Status        | Event Scope  | Origin Type
| ------------------------ | ------------- | ------------ | -----------
| Message sent to channel  | Done ✅    | Local (channel) | Slack Message
| Receptionist App mentioned in channel | Planned | Local (channel) | Slack Message
| Custom slash command: `/rec-cmd <my_command>`  | Planned | Global | Slash Command
| Webhook sent to Receptionist Server   | Not Planned | Global      | Server Event

## Conditions to check before triggering a response
| Condition        | Status        | Eligible Origin Types
| ---------------- | ------------- | ----------------------
| Matches a Regex  | Done ✅   | Slack Message
| Matches a Phrase | Done ✅   | Slack Message
| Any Message (every new top-level post from a person) | Done ✅   | Slack Message
| Is From a specific User | Planned | Slack Message

## Actions that a Response can take
| Action        | Status        | Eligible Origin Types
| ------------- | ------------- | ----------------------
React with Emoji (also triggers Slack Workflows) | Done ✅    | Slack Message
Send Message To Thread | Done ✅    | Slack Message
Tag Pagerduty oncall for <X> team in thread | Done ✅    | Slack Message
Send Message To Channel | Done ✅   | Slack Message
Tag Pagerduty oncall for <X> team in channel | Planned   | Slack Message
Send Message To User | Planned   | Slack Message
Tag User Group in thread (e.g. an on-call rotation like `@batman`) | Done ✅ | Slack Message
Tag User in thread | Planned | Slack Message
Tag User in Channel | Planned | Slack Message
Forward message to a channel | Planned   | Slack Message
Forward message to a user | Planned   | Slack Message
send webhook with custom payload | Planned   | Slack Message


## Example: On-Call Triage Channel
Tag your on-call rotation's Slack user group under every new request in a channel:

1. Invite the bot to the channel (`/invite @Receptionist Bot`). It only receives messages from channels it's a member of.
2. Run `/rec-manage` and choose **Create a Receptionist Response**.
3. Select the channel, set the condition type to **Any Message**, and set the action to **Tag User Group in Thread**.
4. Enter the group's handle (e.g. `batman`) and, optionally, a message such as `is on call and will triage this`.

Only new top-level posts from people are triaged, including posts with files attached. Thread replies, bot/integration messages, and join/topic notices are ignored.

The mention is posted with Slack's `link_names` option, which turns `@batman` into a real group mention. If your workspace restricts who can mention user groups, allow the bot to do so.

## Known Bugs & Limitations

### Limitations
- App will not scan bot messages, hidden messages, threaded messages, or system messages (joins, topic changes, etc.) to help prevent infinite loops or negatively impacting the signal-to-noise ratio of the channel.
  - listening for bot messages may be introduced in the future but only if the message condition is scoped to that single bot (user-specific message conditions have not been written yet, which blocks this bot message feature)


### Bugs
#### Listener Validation in Modal
**Intent:** If listener channel is empty in the Management Modal, we return an errors object response to Slack to display an error and prevent the view closing.

**Bug:** The view stays open correctly, However the error does not display.

**Situation Report:** We are confident the http response is being sent correctly to Slack because if anything is incorrect, Slack will display a connection error in the modal. We encountered this previously when the content-type was incorrect or when the `errors` object contained an invalid Block_ID. Since neither of those are happening now, I am inclined to believe this is either a bug or limitation on Slack's end with the Conversations Select Section Block
  - https://api.slack.com/surfaces/modals/using#displaying_errors

## Special Thanks & Shoutouts
- @abdolence for creating the excellent [`slack-morphism` library](https://github.com/abdolence/slack-morphism-rust).
  - `slack-morphism` strongly types nearly everything you need to work with Slack, including block kit models which are a huge pain point when doing highly reactive & dynamic UIs like the Receptionist Bot. This app would not have been possible without his work!
  - @abdolence also [quickly responded to questions](https://github.com/abdolence/slack-morphism-rust/issues/69) with thorough answers and helpful tips
- @davidpdrsn for the [Axum](https://github.com/tokio-rs/axum) web application framework.
  - Axum is easy to use and is built with `hyper` & `tokio`, but also uses the `Tower` ecosystem so that you can share middleware/services/utilities, between any other framework that uses `hyper` or `tonic`. You can also often share code between server-side and client side implementations.
  - You can apply middlewares & Layers to only affect certain routes. In this App we use a Slack Verification Middleware from `slack-morphism` to protect our routes that expect to receive traffic from Slack, but not for other routes.
  - @davidpdrsn also [quickly helped out when I struggled to integrate an authentication middleware](https://github.com/tokio-rs/axum/discussions/625).
- @yusuphisms for experimenting with the Pagerduty API to enable new bot features, helping incorporate Docker Compose & DynamoDB support, and setting up for integration tests.
- @ubaniabalogun for thoroughly designing an effective DynamoDB model to enable a wide range of queries with a single Table.
- @shadyproject for helping load test and brainstorming deployment & database strategies.
- Everyone who has worked on [`strum`](https://github.com/Peternator7/strum) which powers up the already great Rust enums
- @bryanburgers for his work on [https://github.com/zenlist/serde_dynamo](serde_dynamo) which makes it easier to use dynamoDB (and the alpha branch supports the brand new aws_rust_sdk!)