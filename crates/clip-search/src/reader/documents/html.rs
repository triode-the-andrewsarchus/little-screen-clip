//! Passive HTML text. No DOM, styling, script execution or resource loading.
use html5ever::{
    LocalName,
    tokenizer::{
        BufferQueue, StartTag, Tag, Token, TokenSink, TokenSinkResult, Tokenizer, states::RawKind,
    },
};
use std::cell::RefCell;

#[derive(Default)]
struct Text {
    body: String,
    hidden: Vec<LocalName>,
    partial: bool,
}

impl Text {
    fn tag(&mut self, tag: Tag) -> TokenSinkResult<()> {
        let name = tag.name.as_ref();
        let start = tag.kind == StartTag;
        if start && matches!(name, "script" | "style" | "template" | "noscript") {
            let mode = match name {
                "script" => TokenSinkResult::RawData(RawKind::ScriptData),
                "style" => TokenSinkResult::RawData(RawKind::Rawtext),
                _ => TokenSinkResult::Continue,
            };
            self.hidden.push(tag.name);
            return mode;
        }
        if !self.hidden.is_empty() {
            if !start && self.hidden.last() == Some(&tag.name) {
                self.hidden.pop();
            }
            return TokenSinkResult::Continue;
        }
        match name {
            "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "section" | "article" => {
                self.body.push('\n')
            }
            "br" | "td" | "th" if start => self.body.push('\n'),
            "img" | "iframe" | "object" | "embed" if start => {
                self.partial = true;
                if name == "img"
                    && let Some(alt) = tag.attrs.iter().find(|a| a.name.local.as_ref() == "alt")
                {
                    self.body.push_str(&alt.value);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

#[derive(Default)]
struct Sink(RefCell<Text>);

impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut text = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => return text.tag(tag),
            Token::CharacterTokens(data) if text.hidden.is_empty() => text.body.push_str(&data),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn extract(text: &str) -> (String, bool) {
    let input = BufferQueue::default();
    input.push_back(text.into());
    let tokenizer = Tokenizer::new(Sink::default(), Default::default());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let output = tokenizer.sink.0.into_inner();
    (output.body, output.partial)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_words_keep_inline_boundaries_and_hide_inactive_text() {
        let (text, partial) = extract(concat!(
            "<style>css</style><script>if (a < b) fetch('hidden')</script>",
            "<noscript>fallback</noscript><template><template>nested</template>secret</template>",
            "<p>finan<b>cial</b> &amp; taxes</p><p>Second paragraph</p>",
        ));
        assert_eq!(text, "\nfinancial & taxes\n\nSecond paragraph\n");
        assert!(!partial);
        let (text, partial) = extract("<img src='https://invalid.test/' alt='map &amp; diagram'>");
        assert_eq!(text, "map & diagram");
        assert!(partial);
    }
}
