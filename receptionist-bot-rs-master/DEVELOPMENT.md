# Development

## Adding a new action

Any changes that will add a new section to the Manager need to add a new variant to the `BlockSectionRouter` to create a new action_id connecting the slack block event to its correct location in the Response.

1. open receptionist-bot-rs/receptionist/src/response/actions.rs
2. add a new Variant to the correct Action Type enum (an action that requires a message event belongs in the MessageAction enum)
3. follow the errors to fill out all the new places this enum is not fully covered due to the new variant branch
   1. _tip_ `cmd + .` on the match will allow you to automatically fill the missing match arms 
4. When you get to the function for `to_value_input_blocks`, this will require new variant(s) for these blocks in the `BlockSectionRouter`