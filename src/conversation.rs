use crate::agent::Event;
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub struct Conversation {
    pub turns: Vec<Turn>,
    pub busy: bool,
    pub stopping: bool,
    pub activity: &'static str,
}

#[derive(Serialize, Deserialize)]
pub struct Turn {
    pub prompt: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    pub steps: Vec<Step>,
    pub outcome: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub enum Step {
    Text(String),
    Tool(Tool),
}

#[derive(Serialize, Deserialize)]
pub struct Tool {
    pub id: String,
    pub title: String,
    pub status: String,
    pub output: String,
    pub expanded: bool,
}

impl Conversation {
    pub fn submit(&mut self, prompt: String, attachments: Vec<String>, connecting: bool) {
        self.turns.push(Turn {
            prompt,
            attachments,
            steps: Vec::new(),
            outcome: None,
        });
        self.busy = true;
        self.stopping = false;
        self.activity = if connecting {
            "Connecting to Prime Agent…"
        } else {
            "Working…"
        };
    }

    pub fn apply(&mut self, event: Event) {
        let Some(turn) = self.turns.last_mut() else {
            return;
        };
        match event {
            Event::Ready(_) if self.busy => self.activity = "Working…",
            Event::Thinking if self.busy => self.activity = "Thinking…",
            Event::Text(text) if self.busy => {
                self.activity = "Writing…";
                if let Some(Step::Text(previous)) = turn.steps.last_mut() {
                    previous.push_str(&text);
                } else {
                    turn.steps.push(Step::Text(text));
                }
            }
            Event::Tool {
                id,
                title,
                status,
                output,
            } if self.busy => {
                let index = turn
                    .steps
                    .iter()
                    .position(|step| matches!(step, Step::Tool(tool) if tool.id == id));
                let index = index.unwrap_or_else(|| {
                    turn.steps.push(Step::Tool(Tool {
                        id,
                        title: "Tool call".into(),
                        status: "pending".into(),
                        output: String::new(),
                        expanded: false,
                    }));
                    turn.steps.len() - 1
                });
                if let Step::Tool(tool) = &mut turn.steps[index] {
                    if let Some(title) = title {
                        tool.title = title;
                    }
                    if let Some(status) = status {
                        tool.status = status;
                    }
                    if !output.is_empty() {
                        if !tool.output.is_empty() {
                            tool.output.push('\n');
                        }
                        tool.output.push_str(&output);
                    }
                    self.activity = match tool.status.as_str() {
                        "in_progress" => "Running tool…",
                        _ => "Working…",
                    };
                }
            }
            Event::Finished(reason) if self.busy => {
                settle_tools(
                    &mut turn.steps,
                    if reason == "cancelled" {
                        "cancelled"
                    } else {
                        "incomplete"
                    },
                );
                turn.outcome = match reason.as_str() {
                    "end_turn" => None,
                    "cancelled" => Some("Stopped".into()),
                    "max_tokens" => Some("Output limit reached".into()),
                    "refusal" => Some("Prime Agent declined this request".into()),
                    _ => Some(format!("Turn ended ({reason})")),
                };
                self.busy = false;
                self.stopping = false;
            }
            Event::PromptError(message) | Event::Disconnected(message) if self.busy => {
                settle_tools(&mut turn.steps, "interrupted");
                turn.outcome = Some(message);
                self.busy = false;
                self.stopping = false;
            }
            _ => {}
        }
    }
}

fn settle_tools(steps: &mut [Step], status: &str) {
    for step in steps {
        if let Step::Tool(tool) = step
            && matches!(tool.status.as_str(), "pending" | "in_progress")
        {
            tool.status = status.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_output_and_tool_result_survive_stop() {
        let mut conversation = Conversation::default();
        conversation.submit("Inspect".into(), vec![], false);
        conversation.apply(Event::Text("Part".into()));
        conversation.apply(Event::Text("ial".into()));
        conversation.apply(Event::Tool {
            id: "a".into(),
            title: Some("Read".into()),
            status: Some("in_progress".into()),
            output: String::new(),
        });
        conversation.apply(Event::Tool {
            id: "a".into(),
            title: None,
            status: Some("completed".into()),
            output: "Hello".into(),
        });
        conversation.apply(Event::Tool {
            id: "b".into(),
            title: Some("Check".into()),
            status: Some("in_progress".into()),
            output: "Started".into(),
        });
        conversation.apply(Event::Finished("cancelled".into()));
        let turn = &conversation.turns[0];
        assert!(matches!(&turn.steps[0], Step::Text(value) if value=="Partial"));
        assert!(
            matches!(&turn.steps[1], Step::Tool(tool) if tool.title=="Read" && tool.output=="Hello")
        );
        assert!(
            matches!(&turn.steps[2], Step::Tool(tool) if tool.status=="cancelled" && tool.output=="Started")
        );
        assert_eq!(turn.steps.len(), 3);
        assert_eq!(turn.outcome.as_deref(), Some("Stopped"));
        assert!(!conversation.busy);
    }
}
