// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/engine/sampling.ts and the tag cleanup in control.ts. Copyright (c) 2026 Frigade, MIT
// (licenses/yogurt-MIT.txt). Its test is ported from app/test/sampling.test.ts.

//! The model, as the rest of this crate sees it: a conversation in, one answer out. The real one is a llama-server
//! on this computer (server.rs); tests use a stand-in.

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self { role: Role::User, content: content.into() }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self { role: Role::Assistant, content: content.into() }
    }
}

pub trait Engine {
    /// The answer to the last (user) message, at most `max_tokens` long, without the model's own control tags.
    fn chat(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error>;

    /// As [`Self::chat`], with little left to chance: for writing up what was said, where another wording may be
    /// another person's.
    fn chat_steady(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error> {
        self.chat(messages, max_tokens)
    }

    /// The answers to questions that have nothing to do with each other, each as [`Self::chat_steady`], in their order.
    /// Fewer than were asked if it stops answering.
    fn each(&mut self, asked: &[String], max_tokens: usize) -> Vec<String> {
        let mut answers = Vec::new();
        for one in asked {
            match self.chat_steady(&[Message::user(one)], max_tokens) {
                Ok(answer) => answers.push(answer),
                Err(error) => {
                    eprintln!("notes: stopped at {} of {}: {error}", answers.len(), asked.len());
                    break;
                }
            }
        }
        answers
    }

    /// Tokens the model can read at once.
    fn context_size(&self) -> usize;

    /// Tokens in a text, by the model's own tokenizer when it can say; a safe guess otherwise.
    fn count(&mut self, text: &str) -> usize {
        guess(text)
    }
}

impl<E: Engine + ?Sized> Engine for &mut E {
    fn chat(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error> {
        (**self).chat(messages, max_tokens)
    }
    fn chat_steady(&mut self, messages: &[Message], max_tokens: usize) -> Result<String, Error> {
        (**self).chat_steady(messages, max_tokens)
    }
    fn each(&mut self, asked: &[String], max_tokens: usize) -> Vec<String> {
        (**self).each(asked, max_tokens)
    }
    fn context_size(&self) -> usize {
        (**self).context_size()
    }
    fn count(&mut self, text: &str) -> usize {
        (**self).count(text)
    }
}

/// A safe guess at tokens: Chinese, Japanese and Korean take about one a character, other text one per three.
pub fn guess(text: &str) -> usize {
    let cjk = text.chars().filter(|c| is_cjk(*c)).count();
    cjk + (text.chars().count() - cjk).div_ceil(3)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF)
}

/// Sampling as each model's makers recommend it. Greedy decoding made long answers fall into word-for-word loops,
/// so every family keeps a little randomness and a presence penalty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampling {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub min_p: f32,
    pub repeat_last_n: u32,
    pub repeat_penalty: f32,
    pub presence_penalty: f32,
}

/// arch: the model file's architecture (general.architecture), e.g. "gemma4", "gpt-oss", "qwen3"
pub fn sampling_for(arch: Option<&str>) -> Sampling {
    // Qwen's thinking-mode settings; also the careful choice for anything unknown
    let qwen = Sampling {
        temperature: 0.6,
        top_p: 0.95,
        top_k: 20,
        min_p: 0.0,
        repeat_last_n: 256,
        repeat_penalty: 1.05,
        presence_penalty: 0.5,
    };
    match arch {
        Some("gemma4") => Sampling { temperature: 1.0, top_p: 0.95, top_k: 64, ..qwen },
        Some("gpt-oss") => Sampling { temperature: 1.0, top_p: 1.0, top_k: 0, ..qwen },
        _ => qwen,
    }
}

/// Gemma 4's own control tags, which it sometimes writes as text; they never belong in an answer. Text before the
/// last end of thinking was thinking.
pub fn clean_answer(text: &str) -> String {
    const TAGS: [&str; 11] = [
        "<|channel>",
        "<|turn>",
        "<|tool_call>",
        "<|tool>",
        "<|think>",
        "<channel|>",
        "<turn|>",
        "<tool_call|>",
        "<tool|>",
        "<think|>",
        "</tool_response>",
    ];
    let mut t = text;
    if let Some(i) = t.rfind("<channel|>") {
        let after = &t[i + "<channel|>".len()..];
        if !after.trim().is_empty() {
            t = after;
        }
    }
    let mut out = t.to_string();
    for tag in TAGS {
        out = out.replace(tag, "");
    }
    out.trim().to_string()
}

/// A stand-in model for tests: answers with `reply`, and keeps every conversation it was given.
pub struct Fake<F: FnMut(&[Message]) -> String> {
    pub reply: F,
    pub context: usize,
    pub seen: Vec<Vec<Message>>,
}

impl<F: FnMut(&[Message]) -> String> Fake<F> {
    pub fn new(reply: F) -> Self {
        Self { reply, context: 16_384, seen: Vec::new() }
    }
}

impl<F: FnMut(&[Message]) -> String> Engine for Fake<F> {
    fn chat(&mut self, messages: &[Message], _max_tokens: usize) -> Result<String, Error> {
        self.seen.push(messages.to_vec());
        Ok(clean_answer(&(self.reply)(messages)))
    }
    fn context_size(&self) -> usize {
        self.context
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_model_family_gets_the_sampling_its_makers_recommend_and_loops_stay_damped_for_all() {
        let s = sampling_for(Some("gemma4"));
        assert_eq!((s.temperature, s.top_p, s.top_k), (1.0, 0.95, 64));
        let s = sampling_for(Some("gpt-oss"));
        assert_eq!((s.temperature, s.top_p), (1.0, 1.0));
        let s = sampling_for(Some("qwen3"));
        assert_eq!((s.temperature, s.top_p, s.top_k), (0.6, 0.95, 20));
        // anything unknown: the careful settings
        assert_eq!(sampling_for(None), sampling_for(Some("qwen3")));
        for a in ["gemma4", "gpt-oss", "qwen3"] {
            assert!(sampling_for(Some(a)).presence_penalty > 0.0 && sampling_for(Some(a)).repeat_penalty > 1.0);
        }
    }

    #[test]
    fn control_tags_and_thinking_are_left_out_of_an_answer() {
        assert_eq!(clean_answer("<|channel>thought\nhmm<channel|>The price is **$24**."), "The price is **$24**.");
        assert_eq!(clean_answer("Done.<turn|>"), "Done.");
        assert_eq!(clean_answer("a < b and <b>bold</b>"), "a < b and <b>bold</b>");
    }

    #[test]
    fn a_guess_counts_one_token_a_character_for_chinese_and_one_per_three_otherwise() {
        assert_eq!(guess("abcdef"), 2);
        assert_eq!(guess("你好abc"), 3);
    }
}
