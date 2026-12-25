//! Reads one pattern, written as a GNU extended regular expression, and translates it to the syntax of `regex-automata`.
//!
//! The contract: for every accepted pattern the translation matches each line that `grep -aiE` matches in a UTF-8 locale
//! and in the C locale. It may match more. A pattern without look-around and negation is monotone, so it is enough that
//! each single character of it matches at least what grep matches there. What cannot be translated that way is refused.

use regex_syntax::hir::{ClassUnicode, ClassUnicodeRange};

/// Why a pattern is refused. A fixed text, because the pattern itself must never be shown.
pub type Refusal = &'static str;

#[cfg(test)]
mod tests;

/// grep repeats up to 32767 times; nobody needs that here, and every repetition costs states of the automaton.
const MAX_COUNT: u32 = 1000;

/// One character outside ASCII as grep can count it: one byte in the C locale, a sequence of up to six in a UTF-8 locale.
const HIGH: &str = r"(?-u:[\x80-\xFF]{1,6})";
/// `cs_CZ.UTF-8` has the collating element "ch": a negated bracket and `\S` take it as one character there.
const PAIR_CH: &str = "(?-u:[cC][hH])";
/// What `\b` reads before and after a letter. A byte outside ASCII always counts as a boundary, which is the wider reading.
const BEFORE_WORD: &str = r"(?:^|(?-u:[^0-9A-Za-z_]))";
const AFTER_WORD: &str = r"(?:$|(?-u:[^0-9A-Za-z_]))";

#[derive(Debug)]
pub struct Pattern {
    alternatives: Vec<Alternative>,
}

#[derive(Debug, Default)]
struct Alternative {
    line_start: bool,
    word_start: bool,
    items: Vec<Item>,
    word_end: bool,
    line_end: bool,
}

#[derive(Debug)]
enum Item {
    Single { what: Single, min: u32, max: Option<u32>, counted: bool },
    Group(Vec<Alternative>),
}

#[derive(Debug)]
enum Single {
    Literal(char),
    Set(Set),
}

/// The characters that `.`, a bracket or a class such as `\w` matches.
#[derive(Debug)]
struct Set {
    ascii: [bool; 128],
    /// Every character outside ASCII is a member.
    high: bool,
    pair_ch: bool,
}

/// The characters grep takes for equal to `c` under `-i`: Unicode simple case folding, and the dotless i, which GNU grep
/// 3.11 with glibc 2.39 also takes for an i.
fn case_variants(c: char) -> Result<Vec<char>, Refusal> {
    let mut class = ClassUnicode::new([ClassUnicodeRange::new(c, c)]);
    class.try_case_fold_simple().map_err(|_| "its case variants are not known")?;
    let mut variants: Vec<char> = class.iter().flat_map(|range| range.start()..=range.end()).collect();
    match c {
        'i' | 'I' => variants.push('ı'),
        'ı' => variants.extend(['i', 'I']),
        _ => {}
    }
    Ok(variants)
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The members of a POSIX class within ASCII, without the newline, which no line contains.
fn posix_class(name: &str) -> Option<fn(u8) -> bool> {
    Some(match name {
        // Case is ignored, so upper and lower hold the same letters.
        "alpha" | "upper" | "lower" => |b| b.is_ascii_alphabetic(),
        "digit" => |b| b.is_ascii_digit(),
        "alnum" => |b| b.is_ascii_alphanumeric(),
        "xdigit" => |b| b.is_ascii_hexdigit(),
        "space" => is_space,
        "blank" => |b| matches!(b, b' ' | b'\t'),
        "punct" => |b| b.is_ascii_punctuation(),
        "print" => |b| matches!(b, b' '..=b'~'),
        "graph" => |b| b.is_ascii_graphic(),
        "cntrl" => |b| b.is_ascii_control(),
        _ => return None,
    })
}

/// The whitespace of the C locale. The standard library leaves out the vertical tab.
pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t'..=b'\r')
}

impl Set {
    fn of(member: impl Fn(u8) -> bool, high: bool, pair_ch: bool) -> Set {
        let mut ascii = [false; 128];
        for b in 0..128u8 {
            ascii[usize::from(b)] = b != b'\n' && member(b);
        }
        Set { ascii, high, pair_ch }
    }

    /// The alternatives outside ASCII that ASCII members bring in by their case, such as the Kelvin sign for k.
    fn high_variants(&self) -> Result<Vec<char>, Refusal> {
        let mut high = vec![];
        for b in (0..128u8).filter(|b| b.is_ascii_alphabetic() && self.ascii[usize::from(*b)]) {
            high.extend(case_variants(char::from(b))?.into_iter().filter(|c| !c.is_ascii()));
        }
        high.sort_unstable();
        high.dedup();
        Ok(high)
    }
}

struct Parser {
    chars: Vec<char>,
    at: usize,
}

const MISPLACED_START: Refusal = "it has a ^ that is not at the start of the pattern, of an alternative, or of a group that stands there";
const MISPLACED_END: Refusal = "it has a $ that is not at the end of the pattern, of an alternative, or of a group that stands there";
const MISPLACED_BOUNDARY: Refusal = "it has a \\b that is not at the start or the end of the pattern or of an alternative outside a group";
const BOUNDARY_NEIGHBOR: Refusal = "it has a \\b that does not stand beside a single letter, digit or _ without a repetition";
const UNCLOSED: Refusal = "it has a ( without its )";
const EMPTY: Refusal = "it has an empty alternative or group";

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_is(&self, ahead: usize, wanted: impl Fn(char) -> bool) -> bool {
        self.chars.get(self.at + ahead).copied().is_some_and(wanted)
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek();
        self.at += 1;
        c
    }

    fn take_if(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += usize::from(found);
        found
    }

    fn take_boundary(&mut self) -> bool {
        let found = self.peek() == Some('\\') && self.peek_is(1, |c| c == 'b');
        self.at += 2 * usize::from(found);
        found
    }

    fn alternatives(&mut self, in_group: bool) -> Result<Vec<Alternative>, Refusal> {
        let mut all = vec![self.alternative(in_group)?];
        while self.take_if('|') {
            all.push(self.alternative(in_group)?);
        }
        Ok(all)
    }

    fn at_end_of_alternative(&self) -> bool {
        matches!(self.peek(), None | Some('|' | ')'))
    }

    fn alternative(&mut self, in_group: bool) -> Result<Alternative, Refusal> {
        let mut a = Alternative { line_start: self.take_if('^'), ..Alternative::default() };
        if !a.line_start && !in_group {
            a.word_start = self.take_boundary();
        }
        while !self.at_end_of_alternative() {
            if self.take_if('$') {
                a.line_end = true;
            } else if self.take_boundary() {
                if in_group {
                    return Err(MISPLACED_BOUNDARY);
                }
                a.word_end = true;
            } else {
                let item = self.item(in_group)?;
                a.items.push(item);
                continue;
            }
            if !self.at_end_of_alternative() {
                return Err(match (a.line_end, self.peek()) {
                    (_, Some('*' | '+' | '?' | '{')) => "it repeats an anchor",
                    (true, _) => MISPLACED_END,
                    _ => MISPLACED_BOUNDARY,
                });
            }
        }
        if in_group && self.peek().is_none() {
            return Err(UNCLOSED);
        }
        if a.items.is_empty() && !a.line_start && !a.line_end {
            return Err(if a.word_start || a.word_end { BOUNDARY_NEIGHBOR } else { EMPTY });
        }
        // GNU grep 3.11 finds "_" with ^($)_($), where neither $ in the middle can hold. Such anchors help nobody.
        for (i, item) in a.items.iter().enumerate() {
            if let Item::Group(inner) = item {
                if i > 0 && inner.iter().any(|a| a.line_start) {
                    return Err(MISPLACED_START);
                }
                if i + 1 < a.items.len() && inner.iter().any(|a| a.line_end) {
                    return Err(MISPLACED_END);
                }
            }
        }
        let boundary_holds = |item: Option<&Item>| match item {
            Some(Item::Single { what: Single::Literal(c), counted: false, .. }) => !c.is_ascii() || c.is_ascii_alphanumeric() || *c == '_',
            _ => false,
        };
        if a.word_start && !boundary_holds(a.items.first()) || a.word_end && !boundary_holds(a.items.last()) {
            return Err(BOUNDARY_NEIGHBOR);
        }
        Ok(a)
    }

    fn item(&mut self, in_group: bool) -> Result<Item, Refusal> {
        if self.take_if('(') {
            if in_group {
                return Err("it has a group inside a group");
            }
            let alternatives = self.alternatives(true)?;
            // Only the end of the pattern or a ) stops the alternatives, and the end is refused there.
            self.at += 1;
            if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
                return Err("it repeats a group");
            }
            return Ok(Item::Group(alternatives));
        }
        let what = self.single()?;
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => self.count().ok_or("it has a { that does not start a repetition such as {2}, {2,} or {2,5}, with counts up to 1000")?,
            _ => return Ok(Item::Single { what, min: 1, max: Some(1), counted: false }),
        };
        // count() stops at its closing brace, so in every case one character is left to step over.
        self.at += 1;
        if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
            return Err("it has two repetitions after one another");
        }
        Ok(Item::Single { what, min, max, counted: true })
    }

    /// Reads `{n}`, `{n,}`, `{n,m}` or `{,m}` up to the closing brace.
    fn count(&mut self) -> Option<(u32, Option<u32>)> {
        self.at += 1;
        let min = self.number()?;
        let max = if self.take_if(',') { self.number()? } else { min };
        let min = min.or(max.map(|_| 0))?;
        (self.peek() == Some('}') && max.is_none_or(|max| min <= max)).then_some((min, max))
    }

    /// None for a number that is too large, Some(None) where there is none.
    fn number(&mut self) -> Option<Option<u32>> {
        let mut n = None;
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            n = Some(n.unwrap_or(0) * 10 + digit);
            if n > Some(MAX_COUNT) {
                return None;
            }
            self.at += 1;
        }
        Some(n)
    }

    fn single(&mut self) -> Result<Single, Refusal> {
        Ok(match self.take().ok_or(EMPTY)? {
            '[' => Single::Set(self.bracket()?),
            '.' => Single::Set(Set::of(|_| true, true, false)),
            '^' => return Err(MISPLACED_START),
            '*' | '+' | '?' | '{' => return Err("it has a repetition with nothing before it"),
            '\\' => match self.take().ok_or("it ends in a backslash")? {
                'w' => Single::Set(Set::of(is_word, true, false)),
                'W' => Single::Set(Set::of(|b| !is_word(b), true, false)),
                's' => Single::Set(Set::of(is_space, true, false)),
                'S' => Single::Set(Set::of(|b| !is_space(b), true, true)),
                '1'..='9' => return Err("it has a back-reference"),
                '<' | '>' => return Err("it has a \\< or \\>; use \\b"),
                c if c.is_ascii_alphanumeric() || !c.is_ascii() || c == '`' || c == '\'' => {
                    return Err("it has a backslash before a character that needs none");
                }
                c => Single::Literal(c),
            },
            c => Single::Literal(c),
        })
    }

    fn bracket(&mut self) -> Result<Set, Refusal> {
        const OPEN: Refusal = "it has a [ without its ]";
        const RANGE: Refusal = "it has a range that is not within a-z, A-Z or 0-9";
        let negated = self.take_if('^');
        let start = self.at;
        let (mut ascii, mut high) = ([false; 128], false);
        loop {
            let c = self.take().ok_or(OPEN)?;
            if c == ']' && self.at > start + 1 {
                break;
            }
            let starts_range = |p: &Parser| p.peek() == Some('-') && p.peek_is(1, |c| c != ']');
            if c == '[' && matches!(self.peek(), Some('=' | '.')) {
                return Err("it has an equivalence class or a collating symbol");
            }
            if c == '[' && self.take_if(':') {
                let name: String = self.chars[self.at..].iter().take_while(|c| **c != ':').collect();
                self.at += name.chars().count() + 1;
                if self.take() != Some(']') {
                    return Err(OPEN);
                }
                let member = posix_class(&name).ok_or("it has a character class with an unknown name")?;
                for b in (0..128u8).filter(|b| member(*b)) {
                    ascii[usize::from(b)] = true;
                }
                // In a UTF-8 locale the other classes have members outside ASCII.
                high |= !matches!(name.as_str(), "digit" | "xdigit");
                if starts_range(self) {
                    return Err(RANGE);
                }
            } else if starts_range(self) {
                self.at += 1;
                let end = self.take().ok_or(OPEN)?;
                let both = |kind: fn(&char) -> bool| kind(&c) && kind(&end);
                if c > end || !(both(char::is_ascii_lowercase) || both(char::is_ascii_uppercase) || both(char::is_ascii_digit)) || starts_range(self) {
                    return Err(RANGE);
                }
                for member in c..=end {
                    ascii[member as usize] = true;
                }
                // In a UTF-8 locale grep orders a range by the collation of the locale: [A-Z] also matches é, and [0-9]
                // matches U+0663 when the pattern goes to the regex matcher of glibc.
                high = true;
            } else if c.is_ascii() {
                ascii[c as usize] = true;
            } else {
                return Err("it has a character outside ASCII inside brackets");
            }
        }
        if let [':', .., ':'] = self.chars[start..self.at - 1] {
            return Err("it has a character class without the outer brackets of [[:alpha:]]");
        }
        let member = |b: u8| ascii[usize::from(b.to_ascii_lowercase())] || ascii[usize::from(b.to_ascii_uppercase())];
        Ok(if negated { Set::of(|b| !member(b), true, true) } else { Set::of(member, high, false) })
    }
}

fn joined(alternatives: &[Alternative]) -> Result<String, Refusal> {
    Ok(alternatives.iter().map(Alternative::translate).collect::<Result<Vec<_>, _>>()?.join("|"))
}

fn byte_class(members: &[u8]) -> String {
    format!("(?-u:[{}])", members.iter().map(|b| format!(r"\x{b:02X}")).collect::<String>())
}

fn char_class(members: &[char]) -> String {
    format!("[{}]", members.iter().map(|c| format!(r"\x{{{:X}}}", u32::from(*c))).collect::<String>())
}

fn repeated(inner: &str, min: u32, max: Option<u32>) -> String {
    format!("(?:{inner}){{{min},{}}}", max.map(|n| n.to_string()).unwrap_or_default())
}

impl Alternative {
    fn translate(&self) -> Result<String, Refusal> {
        let mut out = String::from(if self.line_start { "^" } else { "" });
        for (i, item) in self.items.iter().enumerate() {
            let word_start = self.word_start && i == 0;
            let word_end = self.word_end && i + 1 == self.items.len();
            match item {
                Item::Group(alternatives) => out += &format!("(?:{})", joined(alternatives)?),
                Item::Single { what, min, max, counted: true } => {
                    let plain = repeated(&what.translate(false, false)?, *min, *max);
                    match what {
                        // In the C locale a repetition after a character outside ASCII repeats only its last byte.
                        Single::Literal(c) if !c.is_ascii() => {
                            let bytes = c.to_string().into_bytes();
                            let (head, last) = bytes.split_at(bytes.len() - 1);
                            let head: String = head.iter().map(|b| byte_class(&[*b])).collect();
                            out += &format!("(?:{plain}|{head}{})", repeated(&byte_class(last), *min, *max));
                        }
                        _ => out += &plain,
                    }
                }
                Item::Single { what, .. } => out += &what.translate(word_start, word_end)?,
            }
        }
        out += if self.line_end { "$" } else { "" };
        Ok(out)
    }

    fn can_be_empty(&self) -> bool {
        self.items.iter().all(|item| match item {
            Item::Single { min, .. } => *min == 0,
            Item::Group(alternatives) => alternatives.iter().any(Alternative::can_be_empty),
        })
    }
}

impl Single {
    fn translate(&self, word_start: bool, word_end: bool) -> Result<String, Refusal> {
        let mut parts = vec![];
        let (ascii, high): (Vec<u8>, Vec<char>) = match self {
            Single::Literal(c) => {
                let (ascii, high): (Vec<char>, Vec<char>) = case_variants(*c)?.into_iter().partition(char::is_ascii);
                (ascii.into_iter().map(|c| c as u8).collect(), high)
            }
            Single::Set(set) => ((0..128u8).filter(|b| set.ascii[usize::from(*b)]).collect(), if set.high { vec![] } else { set.high_variants()? }),
        };
        if !ascii.is_empty() {
            let (before, after) = (if word_start { BEFORE_WORD } else { "" }, if word_end { AFTER_WORD } else { "" });
            parts.push(format!("{before}{}{after}", byte_class(&ascii)));
        }
        if !high.is_empty() {
            parts.push(char_class(&high));
        }
        if let Single::Set(set) = self {
            parts.extend(set.high.then(|| HIGH.to_string()));
            parts.extend(set.pair_ch.then(|| PAIR_CH.to_string()));
        }
        Ok(format!("(?:{})", parts.join("|")))
    }
}

impl Pattern {
    /// Reads one line of the patterns file.
    pub fn parse(line: &[u8]) -> Result<Pattern, Refusal> {
        let text = std::str::from_utf8(line).map_err(|_| "it has bytes that are not UTF-8")?;
        if text.contains(['\n', '\0']) {
            return Err("it has a newline or a NUL character");
        }
        let mut parser = Parser { chars: text.chars().collect(), at: 0 };
        let alternatives = parser.alternatives(false)?;
        match parser.peek() {
            None => Ok(Pattern { alternatives }),
            Some(_) => Err("it has a ) without its ("),
        }
    }

    /// The pattern in the syntax of `regex-automata`, for a search in one line at a time, without its newline.
    pub fn translate(&self) -> Result<String, Refusal> {
        joined(&self.alternatives)
    }

    /// Whether the pattern can match the empty string somewhere. Only such a pattern can match every line.
    pub(crate) fn can_be_empty(&self) -> bool {
        self.alternatives.iter().any(Alternative::can_be_empty)
    }
}
