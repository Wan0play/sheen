//! A single-line text field without the drawing. Positions count characters, not bytes.
use std::collections::VecDeque;

const MAX_UNDO: usize = 128;

#[derive(Clone, Debug, Default)]
pub struct TextBox {
    pub text: String,
    pub caret: usize,
    /// The other end of the selection.
    pub anchor: usize,
    undo_stack: VecDeque<(String, usize, usize)>,
    redo_stack: VecDeque<(String, usize, usize)>,
}

impl PartialEq for TextBox {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.caret == other.caret && self.anchor == other.anchor
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Sep,
    Space,
}

fn classify(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() {
        CharClass::Word
    } else {
        CharClass::Sep
    }
}

impl TextBox {
    pub fn new(text: &str) -> Self {
        let n = text.chars().count();
        Self { text: text.into(), caret: n, anchor: n, undo_stack: VecDeque::new(), redo_stack: VecDeque::new() }
    }
    pub fn len(&self) -> usize {
        if self.text.is_ascii() {
            self.text.len()
        } else {
            self.text.chars().count()
        }
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn set(&mut self, text: &str) {
        *self = Self::new(text);
    }
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn byte_of(&self, at: usize) -> usize {
        if at == 0 {
            return 0;
        }
        if self.text.is_ascii() {
            return at.min(self.text.len());
        }
        self.text.char_indices().nth(at).map_or(self.text.len(), |(b, _)| b)
    }
    pub fn selected_str(&self) -> &str {
        let (a, b) = self.selection();
        &self.text[self.byte_of(a)..self.byte_of(b)]
    }
    pub fn selected(&self) -> String {
        self.selected_str().to_string()
    }
    /// The text before a position, for measuring.
    pub fn before_str(&self, at: usize) -> &str {
        &self.text[..self.byte_of(at)]
    }
    pub fn before(&self, at: usize) -> String {
        self.before_str(at).to_string()
    }
    fn replace(&mut self, a: usize, b: usize, with: &str) {
        let len = self.len();
        let (a, b) = (a.min(b).min(len), a.max(b).min(len));
        let (ba, bb) = (self.byte_of(a), self.byte_of(b));
        if ba == bb && with.is_empty() {
            return;
        }
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back((self.text.clone(), self.caret, self.anchor));
        self.redo_stack.clear();
        self.text.replace_range(ba..bb, with);
        self.caret = a + with.chars().count();
        self.anchor = self.caret;
    }
    pub fn undo(&mut self) -> bool {
        let Some((text, caret, anchor)) = self.undo_stack.pop_back() else {
            return false;
        };
        if self.redo_stack.len() >= MAX_UNDO {
            self.redo_stack.pop_front();
        }
        self.redo_stack.push_back((std::mem::replace(&mut self.text, text), self.caret, self.anchor));
        self.caret = caret;
        self.anchor = anchor;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some((text, caret, anchor)) = self.redo_stack.pop_back() else {
            return false;
        };
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back((std::mem::replace(&mut self.text, text), self.caret, self.anchor));
        self.caret = caret;
        self.anchor = anchor;
        true
    }
    pub fn insert(&mut self, s: &str) {
        // One line only: pasted line breaks become spaces.
        const MOST: usize = 2000;
        let (a, b) = self.selection();
        let budget = MOST.saturating_sub(self.len().saturating_sub(b - a));
        let mut clean = String::new();
        let mut chars = s.trim_end_matches(['\r', '\n']).chars().peekable();
        let mut count = 0usize;
        while let Some(c) = chars.next() {
            if count >= budget {
                break;
            }
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
                clean.push(' ');
            } else if c.is_control() {
                clean.push(' ');
            } else {
                clean.push(c);
            }
            count += 1;
        }
        self.replace(a, b, &clean);
    }
    fn to(&self, m: Move) -> usize {
        let len = self.len();
        let i = self.caret.min(len);
        match m {
            Move::Left => i.saturating_sub(1),
            Move::Right => (i + 1).min(len),
            Move::Start => 0,
            Move::End => len,
            Move::WordLeft => {
                let byte = self.byte_of(i);
                let mut rev = self.text[..byte].chars().rev();
                let mut moved = 0usize;
                let mut first_non_space = None;
                for c in rev.by_ref() {
                    moved += 1;
                    if !c.is_whitespace() {
                        first_non_space = Some(c);
                        break;
                    }
                }
                if let Some(c) = first_non_space {
                    let cls = classify(c);
                    for c in rev {
                        if classify(c) == cls {
                            moved += 1;
                        } else {
                            break;
                        }
                    }
                }
                i - moved
            }
            Move::WordRight => {
                let byte = self.byte_of(i);
                let mut it = self.text[byte..].chars().peekable();
                let mut moved = 0usize;
                if let Some(&first) = it.peek() {
                    let cls = classify(first);
                    if cls != CharClass::Space {
                        while let Some(&c) = it.peek() {
                            if classify(c) == cls {
                                it.next();
                                moved += 1;
                            } else {
                                break;
                            }
                        }
                    }
                }
                while let Some(&c) = it.peek() {
                    if c.is_whitespace() {
                        it.next();
                        moved += 1;
                    } else {
                        break;
                    }
                }
                i + moved
            }
        }
    }
    pub fn go(&mut self, m: Move, select: bool) {
        let (a, b) = self.selection();
        self.caret = match m {
            // Arrow keys drop a selection at its edge.
            Move::Left if !select && a != b => a,
            Move::Right if !select && a != b => b,
            _ => self.to(m),
        };
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn place(&mut self, at: usize, select: bool) {
        self.caret = at.min(self.len());
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.len());
    }
    pub fn select_word(&mut self) {
        let len = self.len();
        if len == 0 {
            self.anchor = 0;
            self.caret = 0;
            return;
        }
        let pos = self.caret.min(len);
        let byte = self.byte_of(pos);
        let right = self.text[byte..].chars().next();
        let left = self.text[..byte].chars().next_back();
        let cls = match (left, right) {
            (_, Some(r)) if classify(r) == CharClass::Word => CharClass::Word,
            (Some(l), _) if classify(l) == CharClass::Word => CharClass::Word,
            (_, Some(r)) => classify(r),
            (Some(l), None) => classify(l),
            (None, None) => return,
        };
        let back = self.text[..byte].chars().rev().take_while(|&c| classify(c) == cls).count();
        let fwd = self.text[byte..].chars().take_while(|&c| classify(c) == cls).count();
        self.anchor = pos - back;
        self.caret = pos + fwd;
    }
    /// Delete the selection, or what `m` jumps over.
    pub fn delete(&mut self, m: Move) {
        let (a, b) = self.selection();
        if a != b {
            return self.replace(a, b, "");
        }
        let t = self.to(m);
        self.replace(t.min(self.caret), t.max(self.caret), "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typing_and_deleting_polish() {
        let mut t = TextBox::default();
        for s in ["ż", "ó", "ł", "w", "\n"] {
            t.insert(s);
        }
        assert_eq!((t.text.as_str(), t.caret), ("żółw", 4));
        t.delete(Move::Left);
        t.go(Move::Start, false);
        t.delete(Move::Right);
        assert_eq!((t.text.as_str(), t.caret), ("ół", 0));
    }
    #[test]
    fn selections() {
        let mut t = TextBox::new("one two three");
        t.go(Move::WordLeft, true);
        assert_eq!(t.selected(), "three");
        t.insert("3");
        assert_eq!(t.text, "one two 3");
        t.select_all();
        t.go(Move::Left, false);
        assert_eq!((t.caret, t.selected().as_str()), (0, ""));
        t.go(Move::WordRight, false);
        assert_eq!(t.caret, 4);
        t.delete(Move::WordRight);
        assert_eq!(t.text, "one 3");
        t.insert("a\r\nb");
        assert_eq!(t.text, "one a b3");
    }

    #[test]
    fn path_words_select_word_and_undo_redo() {
        let mut t = TextBox::new(r"C:\Users\foo-bar.txt");
        assert_eq!(t.before_str(2), "C:");
        t.go(Move::WordLeft, true);
        assert_eq!(t.selected_str(), "txt");
        t.go(Move::WordLeft, false);
        t.go(Move::WordLeft, true);
        assert_eq!(t.selected_str(), "bar");

        t.place(14, false);
        t.select_word();
        assert_eq!(t.selected_str(), "bar");

        t.insert("baz");
        assert_eq!(t.text, r"C:\Users\foo-baz.txt");
        assert!(t.undo());
        assert_eq!(t.text, r"C:\Users\foo-bar.txt");
        assert!(t.redo());
        assert_eq!(t.text, r"C:\Users\foo-baz.txt");
        assert!(!t.redo());

        // Custom PartialEq ignores undo/redo history.
        let fresh = TextBox::new(r"C:\Users\foo-baz.txt");
        let mut placed = fresh.clone();
        placed.place(t.caret, false);
        assert_eq!(t, placed);
    }
}
