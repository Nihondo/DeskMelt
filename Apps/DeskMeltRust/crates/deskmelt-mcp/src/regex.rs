//! Minimal linear-time Thompson NFA regular expression matcher for window-title allowlists and `wait` conditions.
//!
//! Operates on Unicode scalar values (`char`) so non-ASCII titles (Japanese, emoji, etc.) match character-by-character.
//! Supports: literals, `.`, `^`, `$`, `*`, `+`, `?`, lazy quantifiers (`*?`, `+?`, `??`), `{m}`, `{m,}`, `{m,n}`,
//! alternation `|`, grouping `(...)` and `(?:...)`, inline case-insensitivity `(?i)` / `(?-i)`, character classes
//! `[abc]`, `[a-z]`, `[^...]`, and escapes (`\d`, `\D`, `\w`, `\W`, `\s`, `\S`, `\n`, `\r`, `\t`, `\.`, etc.).

use std::fmt;

#[derive(Clone, Debug)]
pub struct Regex {
    pattern: String,
    program: Vec<Instr>,
}

#[derive(Clone, Debug)]
enum ClassItem {
    Single(char),
    Range(char, char),
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

#[derive(Clone, Debug)]
struct CharClass {
    negated: bool,
    case_insensitive: bool,
    items: Vec<ClassItem>,
}

impl CharClass {
    fn matches(&self, ch: char) -> bool {
        let hit = self.items.iter().any(|item| match *item {
            ClassItem::Single(c) => chars_equal(c, ch, self.case_insensitive),
            ClassItem::Range(lo, hi) => {
                if self.case_insensitive {
                    let c_lo = lo.to_lowercase().next().unwrap_or(lo);
                    let c_hi = hi.to_lowercase().next().unwrap_or(hi);
                    let c_ch = ch.to_lowercase().next().unwrap_or(ch);
                    (c_lo..=c_hi).contains(&c_ch)
                } else {
                    (lo..=hi).contains(&ch)
                }
            }
            ClassItem::Digit => ch.is_ascii_digit(),
            ClassItem::NotDigit => !ch.is_ascii_digit(),
            ClassItem::Word => ch.is_alphanumeric() || ch == '_',
            ClassItem::NotWord => !(ch.is_alphanumeric() || ch == '_'),
            ClassItem::Space => ch.is_whitespace(),
            ClassItem::NotSpace => !ch.is_whitespace(),
        });
        if self.negated { !hit } else { hit }
    }
}

fn chars_equal(a: char, b: char, case_insensitive: bool) -> bool {
    if a == b {
        return true;
    }
    if !case_insensitive {
        return false;
    }
    a.to_lowercase().eq(b.to_lowercase())
}

#[derive(Clone, Debug)]
enum Matcher {
    Any,
    Literal(char, bool),
    Class(CharClass),
}

impl Matcher {
    fn matches(&self, ch: char) -> bool {
        match self {
            Self::Any => ch != '\n',
            Self::Literal(expected, ci) => chars_equal(*expected, ch, *ci),
            Self::Class(class) => class.matches(ch),
        }
    }
}

#[derive(Clone, Debug)]
enum Instr {
    Char(Matcher),
    AnchorStart,
    AnchorEnd,
    Jump(usize),
    Split(usize, usize),
    Match,
}

#[derive(Clone, Debug)]
enum Ast {
    Empty,
    AnchorStart,
    AnchorEnd,
    Match(Matcher),
    Seq(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat { inner: Box<Ast>, min: usize, max: Option<usize>, greedy: bool },
}

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
    case_insensitive: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_alt(&mut self) -> Result<Ast, String> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.next();
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 { Ok(branches.pop().expect("one")) } else { Ok(Ast::Alt(branches)) }
    }

    fn parse_seq(&mut self) -> Result<Ast, String> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if matches!(ch, '|' | ')') {
                break;
            }
            if let Some(atom) = self.parse_quantified()? {
                items.push(atom);
            }
        }
        match items.len() {
            0 => Ok(Ast::Empty),
            1 => Ok(items.pop().expect("one")),
            _ => Ok(Ast::Seq(items)),
        }
    }

    fn parse_quantified(&mut self) -> Result<Option<Ast>, String> {
        let Some(atom) = self.parse_atom()? else { return Ok(None) };
        let mut current = atom;
        loop {
            let (min, max) = match self.peek() {
                Some('*') => {
                    self.next();
                    (0, None)
                }
                Some('+') => {
                    self.next();
                    (1, None)
                }
                Some('?') => {
                    self.next();
                    (0, Some(1))
                }
                Some('{') => {
                    let saved = self.pos;
                    if let Some(bounds) = self.try_parse_braces()? {
                        bounds
                    } else {
                        self.pos = saved;
                        break;
                    }
                }
                _ => break,
            };
            let greedy = if self.peek() == Some('?') {
                self.next();
                false
            } else {
                true
            };
            current = Ast::Repeat { inner: Box::new(current), min, max, greedy };
        }
        Ok(Some(current))
    }

    fn try_parse_braces(&mut self) -> Result<Option<(usize, Option<usize>)>, String> {
        if self.next() != Some('{') {
            return Ok(None);
        }
        let min = match self.parse_number() {
            Some(n) => n,
            None => return Ok(None),
        };
        let max = match self.peek() {
            Some('}') => {
                self.next();
                Some(min)
            }
            Some(',') => {
                self.next();
                if self.peek() == Some('}') {
                    self.next();
                    None
                } else {
                    let Some(m) = self.parse_number() else { return Ok(None) };
                    if self.next() != Some('}') {
                        return Ok(None);
                    }
                    if m < min {
                        return Err(format!("invalid repetition range {{{min},{m}}}"));
                    }
                    Some(m)
                }
            }
            _ => return Ok(None),
        };
        if max.unwrap_or(min) > 1000 {
            return Err("repetition bound exceeds maximum (1000)".into());
        }
        Ok(Some((min, max)))
    }

    fn parse_number(&mut self) -> Option<usize> {
        let start = self.pos;
        let mut value = 0usize;
        while let Some(ch) = self.peek() {
            if let Some(d) = ch.to_digit(10) {
                self.next();
                value = value.saturating_mul(10).saturating_add(d as usize);
            } else {
                break;
            }
        }
        (self.pos > start).then_some(value)
    }

    fn parse_atom(&mut self) -> Result<Option<Ast>, String> {
        let Some(ch) = self.next() else { return Ok(None) };
        match ch {
            '^' => Ok(Some(Ast::AnchorStart)),
            '$' => Ok(Some(Ast::AnchorEnd)),
            '.' => Ok(Some(Ast::Match(Matcher::Any))),
            '*' | '+' | '?' => Err(format!("unexpected quantifier '{ch}'")),
            '[' => self.parse_class().map(Some),
            '(' => self.parse_group(),
            '\\' => self.parse_escape().map(Some),
            other => Ok(Some(Ast::Match(Matcher::Literal(other, self.case_insensitive)))),
        }
    }

    fn parse_group(&mut self) -> Result<Option<Ast>, String> {
        let saved_ci = self.case_insensitive;
        if self.peek() == Some('?') {
            self.next();
            if self.peek() == Some(':') {
                self.next();
            } else {
                let mut negate = false;
                let mut saw_flag = false;
                loop {
                    match self.peek() {
                        Some('i') => {
                            self.next();
                            self.case_insensitive = !negate;
                            saw_flag = true;
                        }
                        Some('-') => {
                            self.next();
                            negate = true;
                        }
                        Some(':') => {
                            self.next();
                            let body = self.parse_alt()?;
                            if self.next() != Some(')') {
                                return Err("unclosed group".into());
                            }
                            self.case_insensitive = saved_ci;
                            return Ok(Some(body));
                        }
                        Some(')') if saw_flag => {
                            self.next();
                            // Inline flag affecting the rest of the current sequence.
                            return Ok(None);
                        }
                        _ => return Err("unsupported group modifier".into()),
                    }
                }
            }
        }
        let body = self.parse_alt()?;
        if self.next() != Some(')') {
            return Err("unclosed group".into());
        }
        self.case_insensitive = saved_ci;
        Ok(Some(body))
    }

    fn parse_escape(&mut self) -> Result<Ast, String> {
        let Some(ch) = self.next() else {
            return Err("trailing backslash in regex".into());
        };
        let matcher = match ch {
            'd' => Matcher::Class(CharClass { negated: false, case_insensitive: false, items: vec![ClassItem::Digit] }),
            'D' => Matcher::Class(CharClass { negated: false, case_insensitive: false, items: vec![ClassItem::NotDigit] }),
            'w' => Matcher::Class(CharClass { negated: false, case_insensitive: false, items: vec![ClassItem::Word] }),
            'W' => Matcher::Class(CharClass { negated: false, case_insensitive: false, items: vec![ClassItem::NotWord] }),
            's' => Matcher::Class(CharClass { negated: false, case_insensitive: false, items: vec![ClassItem::Space] }),
            'S' => Matcher::Class(CharClass { negated: false, case_insensitive: false, items: vec![ClassItem::NotSpace] }),
            'n' => Matcher::Literal('\n', self.case_insensitive),
            'r' => Matcher::Literal('\r', self.case_insensitive),
            't' => Matcher::Literal('\t', self.case_insensitive),
            other => Matcher::Literal(other, self.case_insensitive),
        };
        Ok(Ast::Match(matcher))
    }

    fn parse_class(&mut self) -> Result<Ast, String> {
        let negated = if self.peek() == Some('^') {
            self.next();
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;
        while let Some(ch) = self.next() {
            if ch == ']' && !first {
                return Ok(Ast::Match(Matcher::Class(CharClass {
                    negated,
                    case_insensitive: self.case_insensitive,
                    items,
                })));
            }
            first = false;
            if ch == '\\' {
                let Some(esc) = self.next() else {
                    return Err("unclosed character class".into());
                };
                match esc {
                    'd' => items.push(ClassItem::Digit),
                    'D' => items.push(ClassItem::NotDigit),
                    'w' => items.push(ClassItem::Word),
                    'W' => items.push(ClassItem::NotWord),
                    's' => items.push(ClassItem::Space),
                    'S' => items.push(ClassItem::NotSpace),
                    'n' => items.push(ClassItem::Single('\n')),
                    'r' => items.push(ClassItem::Single('\r')),
                    't' => items.push(ClassItem::Single('\t')),
                    c => items.push(ClassItem::Single(c)),
                }
                continue;
            }
            if self.peek() == Some('-')
                && self.chars.get(self.pos + 1).is_some_and(|&next_ch| next_ch != ']')
            {
                self.next(); // '-'
                let end_raw = self.next().ok_or_else(|| "unclosed character class".to_string())?;
                let end = if end_raw == '\\' {
                    let esc = self.next().ok_or_else(|| "unclosed character class".to_string())?;
                    match esc {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        c => c,
                    }
                } else {
                    end_raw
                };
                if end < ch {
                    return Err(format!("invalid character range {ch}-{end}"));
                }
                items.push(ClassItem::Range(ch, end));
            } else {
                items.push(ClassItem::Single(ch));
            }
        }
        Err("unclosed character class".into())
    }
}

fn compile_ast(ast: &Ast, out: &mut Vec<Instr>) {
    match ast {
        Ast::Empty => {}
        Ast::AnchorStart => out.push(Instr::AnchorStart),
        Ast::AnchorEnd => out.push(Instr::AnchorEnd),
        Ast::Match(m) => out.push(Instr::Char(m.clone())),
        Ast::Seq(items) => {
            for item in items {
                compile_ast(item, out);
            }
        }
        Ast::Alt(branches) => {
            let mut jump_patches = Vec::new();
            for (index, branch) in branches.iter().enumerate() {
                if index + 1 < branches.len() {
                    let split_idx = out.len();
                    out.push(Instr::Split(split_idx + 1, 0));
                    compile_ast(branch, out);
                    let jump_idx = out.len();
                    out.push(Instr::Jump(0));
                    jump_patches.push(jump_idx);
                    let next_branch = out.len();
                    if let Instr::Split(_, ref mut second) = out[split_idx] {
                        *second = next_branch;
                    }
                } else {
                    compile_ast(branch, out);
                }
            }
            let end = out.len();
            for patch in jump_patches {
                if let Instr::Jump(ref mut target) = out[patch] {
                    *target = end;
                }
            }
        }
        Ast::Repeat { inner, min, max, greedy } => {
            for _ in 0..*min {
                compile_ast(inner, out);
            }
            match max {
                None => {
                    let loop_start = out.len();
                    out.push(Instr::Split(0, 0));
                    let body_start = out.len();
                    compile_ast(inner, out);
                    out.push(Instr::Jump(loop_start));
                    let after = out.len();
                    out[loop_start] = if *greedy {
                        Instr::Split(body_start, after)
                    } else {
                        Instr::Split(after, body_start)
                    };
                }
                Some(max_count) => {
                    let optional = max_count.saturating_sub(*min);
                    for _ in 0..optional {
                        let split_idx = out.len();
                        out.push(Instr::Split(0, 0));
                        let body_start = out.len();
                        compile_ast(inner, out);
                        let after = out.len();
                        out[split_idx] = if *greedy {
                            Instr::Split(body_start, after)
                        } else {
                            Instr::Split(after, body_start)
                        };
                    }
                }
            }
        }
    }
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Self, String> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parser = Parser { chars: &chars, pos: 0, case_insensitive: false };
        let ast = parser.parse_alt()?;
        if parser.pos != chars.len() {
            return Err(format!("unexpected '{}' at position {}", chars[parser.pos], parser.pos));
        }
        let mut program = Vec::new();
        compile_ast(&ast, &mut program);
        program.push(Instr::Match);
        Ok(Self { pattern: pattern.to_string(), program })
    }

    pub fn as_str(&self) -> &str {
        &self.pattern
    }

    /// Returns true if the pattern matches anywhere in `text` (unanchored unless `^`/`$` are used).
    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        // Try starting at every character position (including end of empty string).
        for start in 0..=chars.len() {
            if self.matches_at(&chars, start) {
                return true;
            }
        }
        false
    }

    fn matches_at(&self, chars: &[char], start: usize) -> bool {
        let len = self.program.len();
        let mut current = Vec::new();
        let mut next = Vec::new();
        let mut seen = vec![0usize; len];
        let mut epoch = 1usize;

        self.add_state(&mut current, 0, chars, start, &mut seen, epoch);

        for pos in start..=chars.len() {
            if current.iter().any(|&pc| matches!(self.program[pc], Instr::Match)) {
                return true;
            }
            if pos == chars.len() || current.is_empty() {
                break;
            }
            let ch = chars[pos];
            epoch += 1;
            next.clear();
            for &pc in &current {
                if let Instr::Char(ref matcher) = self.program[pc]
                    && matcher.matches(ch)
                {
                    self.add_state(&mut next, pc + 1, chars, pos + 1, &mut seen, epoch);
                }
            }
            std::mem::swap(&mut current, &mut next);
        }
        current.iter().any(|&pc| matches!(self.program[pc], Instr::Match))
    }

    fn add_state(
        &self,
        list: &mut Vec<usize>,
        pc: usize,
        chars: &[char],
        pos: usize,
        seen: &mut [usize],
        epoch: usize,
    ) {
        let mut stack = vec![pc];
        while let Some(ip) = stack.pop() {
            if ip >= self.program.len() || seen[ip] == epoch {
                continue;
            }
            seen[ip] = epoch;
            match self.program[ip] {
                Instr::Jump(target) => stack.push(target),
                Instr::Split(a, b) => {
                    stack.push(b);
                    stack.push(a);
                }
                Instr::AnchorStart => {
                    if pos == 0 {
                        stack.push(ip + 1);
                    }
                }
                Instr::AnchorEnd => {
                    if pos == chars.len() {
                        stack.push(ip + 1);
                    }
                }
                Instr::Char(_) | Instr::Match => list.push(ip),
            }
        }
    }
}

impl fmt::Display for Regex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.pattern)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_anchors_alternation_and_classes() {
        let r = Regex::new(r"^Untitled(-\d+)?\.txt$").unwrap();
        assert!(r.is_match("Untitled.txt"));
        assert!(r.is_match("Untitled-12.txt"));
        assert!(!r.is_match("My Untitled.txt"));
        assert!(!r.is_match("Untitled.txt.bak"));

        let alt = Regex::new(r"(メモ帳|Notepad)").unwrap();
        assert!(alt.is_match("無題 - メモ帳"));
        assert!(alt.is_match("Untitled - Notepad"));
        assert!(!alt.is_match("Finder"));
    }

    #[test]
    fn case_insensitive_and_ranges() {
        let r = Regex::new(r"(?i)^hello [a-z0-9_]+$").unwrap();
        assert!(r.is_match("Hello World_1"));
        assert!(!r.is_match("Hello!"));
    }

    #[test]
    fn repetition_bounds_and_invalid_patterns() {
        let r = Regex::new(r"^a{2,4}b*$").unwrap();
        assert!(!r.is_match("a"));
        assert!(r.is_match("aa"));
        assert!(r.is_match("aaaabbb"));
        assert!(!r.is_match("aaaaa"));

        assert!(Regex::new(r"[abc").is_err());
        assert!(Regex::new(r"(abc").is_err());
        assert!(Regex::new(r"*abc").is_err());
        assert!(Regex::new(r"[z-a]").is_err());
    }
}
