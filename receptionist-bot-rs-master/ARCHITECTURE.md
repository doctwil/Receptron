# Architecture

- [Architecture](#architecture)
  - [Design Philosophy](#design-philosophy)
  - [Code Map](#code-map)
  - [Components](#components)
  - [High-Level Features](#high-level-features)

## Design Philosophy
- Write code in a way that users can extend it for their own environment
  - Use enums so all things are extensible & compile-time checks are thorough when adding new features
    - Use `strum` crate to supercharge enums
  - Allow users to use the database type they prefer
    - Database choice is locked behind `cargo` feature flags.
    - If a user would rather use postgres instead of dynamoDB, they can add a postgres option in the `./receptionist/src/database` directory, which only requires writing the ~ 5 CRUD operations needed for that new database
  - Allow users to deploy how they prefer
    - we currently have examples for deploying as a standalone server on AWS, as serverless functions on AWS, and local development (with & without Docker).
    - Examples for GCP or other environments would be welcome.


## Code Map
- [`./receptionist`](./receptionist) - Rust library for all common code powering the Receptionist Bot.
  - [`receptionist/config`](./receptionist/config) - The bot's configuration struct and initialization code.
  - [`receptionist/database`](./receptionist/src/database/mod.rs) - code for all database types. database selection is controlled by cargo feature flags, with all databases using the same function names
  - [`receptionist/manager`](./receptionist/src/manager/mod.rs) - code for the Slack modal where users can manage their automations
  - [`receptionist/pagerduty`](./receptionist/src/pagerduty/mod.rs) - Pagerduty client to find the oncall user for a specific team
  - [`receptionist/response`](./receptionist/src/response/mod.rs) - Core code for the Receptionist's main data model, the Response. Automations are basically all boiled down to a single Response struct.
  - [`receptionist/slack`](./receptionist/src/slack/mod.rs) - All Slack code that isnt specific to the design of the Management interface
- [`./rec_server`](./rec_server) - Rust (Axum) Webserver for deploying the Receptionist Bot as a standalone server application.
- `./rec_lambda_commands`, `./rec_lambda_events`, `./rec_lambda_interactions`
  - Rust binaries for deploying the Receptionist Bot as serverless Lambda Functions behind an AWS API Gateway.
  - Each function covers a specific http route: `/commands`, `/events`, `/interactions`
- [`./terraform_aws`](./terraform_aws) - contains 3 different terraform deployments for the bot
  1. `terraform_aws/remote-state` is required to deploy the bot in either server or serverless mode
  2. `terraform_aws/server` will deploy the bot using ECS on a `t4g.nano` EC2 instance
  3. `terraform_aws/serverless` will deploy the bot as 3 Lambda Functions and an API Gateway
- [`./xtask`](./xtask) - [common use cases typically reserved for makefiles](https://github.com/matklad/cargo-xtask/)
  - **To view available commands, run**:
    ```sh
      cargo xtask help
    ```



## Components
- DynamoDB is used for persistent app data such as Authentication, Channel Configurations for user-configured actions & triggers, 


## High-Level Features
- Process the following Slack Event Subscriptions:
  - [ ] `message` : search messages for user-defined Match values and do their configured action
- Users can create a Condition for the bot to search messages for.
- Users can create an Action for the bot to take when any of their Condition criteria is met.
- Supported Match features:
  - [ ] Look for a phrase within a message
  - [ ] Parse message using a Regex string
- Supported  features:
  - [ ] React to a message with an emoji (**useful for _triggering_ Slack Workflows**)
  - [ ] Find a specific PagerDuty team & tag their oncall user in the thread
  - [ ] Find a specific PagerDuty team & page them
  - [ ] Ping a specific user with a threaded message (duplicate of Slack workflows)
  - [ ] Reply with a predefined message like an FAQ (duplicate of Slack workflows)
-  slash command keywords are user configurable via env, uses default if no env set
  - [ ] /config, /update, etc
- slash commands
  - [ ] /rec-config : CRUD modal for Matches & Actions
  - [ ] /rec-list   : ephemeral message of all configured Matches & Actions

