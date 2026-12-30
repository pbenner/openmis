use crate::{
    components::receipt::Mutation,
    files::command::{Command, Outcome},
    transport::{Client, UiError},
};
use openmis_contracts::dto;
use std::{future::Future, pin::Pin};
impl Mutation for Command {
    type Output = Outcome;
    fn pending_label(&self) -> &'static str {
        "File operation"
    }
    fn operation(&self) -> &'static str {
        Command::operation(self)
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let intent = self.clone();
        Box::pin(async move { Command::send(&intent, &client, &key).await })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Outcome> {
        Command::accepted(self, operation)
    }
    fn message(&self, _: &Outcome) -> String {
        Command::message(self).into()
    }
}
