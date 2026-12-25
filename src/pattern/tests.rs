use super::*;
use crate::matcher::{Patterns, usable};

fn joined_in(patterns: &[&str], cache_bytes: usize) -> Option<Patterns> {
    let patterns = patterns.iter().map(|text| usable(text)).collect::<Result<Vec<_>, _>>().ok()?;
    Patterns::join_with(&[(String::new(), patterns)], cache_bytes)
}

fn automaton(patterns: &[&str]) -> Option<Patterns> {
    joined_in(patterns, 32 << 20)
}

// --- a second reading of the parsed pattern: slow, plain, and without the automaton

/// Every position at which `what` can end when it starts at `at`.
fn single_ends(what: &Single, line: &[u8], at: usize, before: bool, after: bool) -> Vec<usize> {
    let word_at = |i: Option<usize>| i.and_then(|i| line.get(i)).is_some_and(|b| is_word(*b));
    let boundaries = |end: usize| !(before && word_at(at.checked_sub(1)) || after && word_at(Some(end)));
    let starts_with = |c: char| line[at..].starts_with(c.to_string().as_bytes());
    match what {
        Single::Literal(c) => {
            let variants = case_variants(*c).unwrap().into_iter().filter(|c| starts_with(*c));
            variants.map(|c| (c, at + c.len_utf8())).filter(|(c, end)| !c.is_ascii() || boundaries(*end)).map(|(_, end)| end).collect()
        }
        Single::Set(set) => {
            let mut ends: Vec<usize> = set.high_variants().unwrap().into_iter().filter(|c| starts_with(*c)).map(|c| at + c.len_utf8()).collect();
            ends.extend(line.get(at).filter(|b| b.is_ascii() && set.ascii[usize::from(**b)]).map(|_| at + 1));
            if set.high {
                ends.extend((1..=line[at..].iter().take_while(|b| !b.is_ascii()).count().min(6)).map(|n| at + n));
            }
            if set.pair_ch && line[at..].len() > 1 && line[at..at + 2].eq_ignore_ascii_case(b"ch") {
                ends.push(at + 2);
            }
            ends
        }
    }
}

fn repeated_ends(step: &dyn Fn(usize) -> Vec<usize>, at: usize, min: u32, max: Option<u32>, longest: usize) -> Vec<usize> {
    let (mut all, mut now) = (vec![], vec![at]);
    // One round more than the line has bytes reaches everything that an endless repetition can reach.
    for round in 0..=max.unwrap_or(min + u32::try_from(longest).unwrap() + 1) {
        if round >= min {
            all.extend(&now);
        }
        now = now.iter().flat_map(|at| step(*at)).collect();
        now.sort_unstable();
        now.dedup();
    }
    all
}

fn item_ends(item: &Item, line: &[u8], at: usize, before: bool, after: bool) -> Vec<usize> {
    match item {
        Item::Group(alternatives) => alternatives.iter().flat_map(|a| alternative_ends(a, line, at)).collect(),
        Item::Single { what, counted: false, .. } => single_ends(what, line, at, before, after),
        Item::Single { what, min, max, .. } => {
            let mut ends = repeated_ends(&|at| single_ends(what, line, at, false, false), at, *min, *max, line.len());
            if let Single::Literal(c) = what
                && !c.is_ascii()
            {
                let bytes = c.to_string().into_bytes();
                let (head, last) = bytes.split_at(bytes.len() - 1);
                if line[at..].starts_with(head) {
                    let last_byte = |at: usize| if line.get(at) == last.first() { vec![at + 1] } else { vec![] };
                    ends.extend(repeated_ends(&last_byte, at + head.len(), *min, *max, line.len()));
                }
            }
            ends
        }
    }
}

fn alternative_ends(a: &Alternative, line: &[u8], at: usize) -> Vec<usize> {
    if a.line_start && at > 0 {
        return vec![];
    }
    let mut ends = vec![at];
    for (i, item) in a.items.iter().enumerate() {
        ends = ends.iter().flat_map(|at| item_ends(item, line, *at, a.word_start && i == 0, a.word_end && i + 1 == a.items.len())).collect();
        ends.sort_unstable();
        ends.dedup();
    }
    ends.retain(|end| !a.line_end || *end == line.len());
    ends
}

fn reference(pattern: &Pattern, line: &[u8]) -> bool {
    let without_nul: Vec<u8> = line.iter().copied().filter(|b| *b != 0).collect();
    let matches = |line: &[u8]| (0..=line.len()).any(|at| pattern.alternatives.iter().any(|a| !alternative_ends(a, line, at).is_empty()));
    matches(&without_nul) || matches(line)
}

// --- random patterns and lines

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % n
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

const SINGLES: &[&str] = &[
    "a",
    "b",
    "c",
    "h",
    "k",
    "K",
    "s",
    "i",
    "1",
    "_",
    "-",
    " ",
    "ž",
    "Č",
    "ß",
    "ſ",
    "ı",
    "€",
    r"\.",
    r"\\",
    "]",
    ".",
    "[ab]",
    "[^a]",
    "[a-c]",
    "[^a-z]",
    "[]a]",
    "[^]a]",
    "[k]",
    "[0-9]",
    "[^h]",
    "[[:alpha:]]",
    "[^[:space:]]",
    "[[:digit:]_]",
    r"\w",
    r"\W",
    r"\s",
    r"\S",
];
const COUNTS: &[&str] = &["*", "+", "?", "{2}", "{1,2}", "{,2}", "{2,}", "{0}"];

fn random_alternative(r: &mut Random, in_group: bool) -> String {
    let mut s = String::new();
    s += if r.chance(20) { "^" } else { "" };
    if !in_group && s.is_empty() && r.chance(20) {
        s += r"\b";
        s += r.pick(&["a", "k", "ž", "1"]);
    }
    for _ in 0..r.below(4) {
        if !in_group && r.chance(20) {
            let alternatives: Vec<String> = (0..=r.below(3)).map(|_| random_alternative(r, true)).collect();
            s += &format!("({})", alternatives.join("|"));
        } else {
            s += r.pick(SINGLES);
            s += if r.chance(25) { r.pick(COUNTS) } else { "" };
        }
    }
    if !in_group && r.chance(20) {
        s += r.pick(&["b\\b", "s\\b", "Č\\b", "_\\b"]);
    }
    s + if r.chance(20) { "$" } else { "" }
}

fn random_line(r: &mut Random) -> Vec<u8> {
    const PARTS: &[&[u8]] = &[
        b"a",
        b"b",
        b"c",
        b"h",
        b"ch",
        b"Ch",
        b"cH",
        b"K",
        b"k",
        b"s",
        b"S",
        b"i",
        b"I",
        b"1",
        b"2",
        b"_",
        b"-",
        b" ",
        b"\t",
        b"\r",
        b"\0",
        b"\0",
        b"\0",
        b".",
        b"\\",
        b"]",
        b"\xff",
        b"\xc5",
        b"\xbe",
        b"\x80",
        b"\xe2\x84",
        b"\xf8\x88\x80\x80\x80",
    ];
    const CHARS: &[&str] = &["ž", "Ž", "č", "Č", "ß", "ẞ", "ſ", "ı", "\u{212a}", "€", "😀"];
    let mut line = vec![];
    for _ in 0..r.below(8) {
        if r.chance(25) { line.extend(r.pick(CHARS).as_bytes()) } else { line.extend(PARTS[r.below(PARTS.len())]) }
    }
    line
}

#[test]
fn the_automaton_agrees_with_the_reference() {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    let (mut accepted, mut hits) = (0, 0);
    for _ in 0..6000 {
        let text = (0..=r.below(2)).map(|_| random_alternative(&mut r, false)).collect::<Vec<_>>().join("|");
        let (Ok(pattern), Some(patterns)) = (Pattern::parse(&text), automaton(&[&text])) else { continue };
        accepted += 1;
        let mut matcher = patterns.matcher();
        for _ in 0..40 {
            let line = random_line(&mut r);
            let expected = reference(&pattern, &line);
            assert_eq!(matcher.is_match(&line), Ok(expected), "{text:?} against {:?}", line.escape_ascii().to_string());
            let piece = 1 + r.below(3);
            let mut state = matcher.start().unwrap();
            line.chunks(piece).for_each(|bytes| matcher.feed(&mut state, bytes).unwrap());
            assert_eq!(
                matcher.end(state).map(|group| group.is_some()),
                Ok(expected),
                "in pieces of {piece}: {text:?} against {:?}",
                line.escape_ascii().to_string()
            );
            hits += usize::from(expected);
        }
    }
    assert!(accepted > 1500 && hits > 10_000, "the random patterns are too poor: {accepted} accepted, {hits} hits");
}

#[test]
fn many_patterns_in_one_automaton_find_what_each_finds_alone() {
    let mut r = Random(0x2545_F491_4F6C_DD1D);
    for _ in 0..60 {
        let texts: Vec<String> = std::iter::repeat_with(|| random_alternative(&mut r, false)).filter(|t| automaton(&[t]).is_some()).take(30).collect();
        let alone: Vec<Pattern> = texts.iter().map(|t| Pattern::parse(t).unwrap()).collect();
        let together = automaton(&texts.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
        let mut matcher = together.matcher();
        for _ in 0..200 {
            let line = random_line(&mut r);
            assert_eq!(matcher.is_match(&line), Ok(alone.iter().any(|p| reference(p, &line))), "{texts:?} against {:?}", line.escape_ascii().to_string());
        }
    }
}

#[test]
fn a_full_cache_loses_no_match() {
    let texts = ["a.{0,30}b[^c]{2,9}k", "[^a]{5,20}s.{3}i$", r"1\W{0,9}h{2}", "(^|[^a-z])a.{7}c", r"\bk[^1]{1,12}_"];
    let [small, large] = [60_000, 256 << 20].map(|cache_bytes| joined_in(&texts, cache_bytes).unwrap());
    let (mut matcher, mut never_full) = (small.matcher(), large.matcher());
    let mut r = Random(0x1234_5678_9ABC_DEF1);
    let (mut hits, mut full, mut full_with_nul) = (0, 0, 0);
    for _ in 0..3000 {
        let line = (0..8).flat_map(|_| random_line(&mut r)).collect::<Vec<u8>>();
        let expected = never_full.is_match(&line).unwrap();
        assert_eq!(matcher.is_match(&line), Ok(expected), "{:?}", line.escape_ascii().to_string());
        let (before, _) = matcher.clear_counts();
        let mut state = matcher.start().unwrap();
        line.chunks(5).for_each(|bytes| matcher.feed(&mut state, bytes).unwrap());
        assert_eq!(matcher.end(state).map(|group| group.is_some()), Ok(expected), "in pieces: {:?}", line.escape_ascii().to_string());
        let (after, with_nul) = matcher.clear_counts();
        hits += usize::from(expected);
        full += after - before;
        full_with_nul += usize::from(with_nul > after);
    }
    assert_eq!(never_full.clear_counts(), (0, 0));
    assert!((300..2700).contains(&hits) && full > 100 && full_with_nul > 0, "{hits} hits, full {full} times, with NUL {full_with_nul} times");
}

#[test]
fn a_match_names_its_group() {
    let groups = [("first", "acme|x$"), ("second", "corp|^x"), ("third", "a.b")].map(|(name, pattern)| (name.to_string(), vec![usable(pattern).unwrap()]));
    let patterns = Patterns::join(&groups).unwrap();
    let mut matcher = patterns.matcher();
    for (line, expected) in [
        (&b"an acme"[..], "first"),
        (b"corp acme", "second"),
        (b"acme corp", "first"),
        (b"xy", "second"),
        (b"yx", "first"),
        (b"a\0b", "third"),
        (b"a\0c x", "first"),
    ] {
        let group = matcher.find(line).unwrap().unwrap();
        assert_eq!(matcher.name(group), expected);
        let mut state = matcher.start().unwrap();
        line.chunks(1).for_each(|bytes| matcher.feed(&mut state, bytes).unwrap());
        assert_eq!(matcher.end(state), Ok(Some(group)));
    }
    assert_eq!(matcher.find(b"nothing"), Ok(None));
}

// --- fixed patterns

fn matches(pattern: &str, line: &[u8]) -> bool {
    let patterns = automaton(&[pattern]).unwrap_or_else(|| panic!("{pattern:?} is refused: {:?}", usable(pattern)));
    patterns.matcher().is_match(line).unwrap()
}

#[test]
fn accepted_patterns() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("acme", &["ACME", "xacmey"], &["acm e"]),
        (r"\bacme\b", &["acme", "an Acme.", "žacme"], &["acmes", "_acme"]),
        (r"\bacme|corp\b", &["acmex", "xcorp"], &["xacmex", "corpx"]),
        (r"\bx\b", &["x", "a x b"], &["ax", "xa"]),
        ("(^|[^a-z])foo", &["foo", "1foo", " Foo", "žfoo"], &["afoo"]),
        ("foo([^a-z]|$)", &["foo", "foo1", "foo "], &["foob"]),
        ("(^a|b$)", &["ab", "xb"], &["xa", "bx"]),
        ("^$", &[""], &["x", " "]),
        ("^acme$|x{3}", &["acme", "axxxa"], &["acme ", "xx"]),
        ("a.c", &["abc", "ažc", "a c"], &["ac"]),
        ("a[^b]c", &["axc", "a\u{1F600}c", "achc"], &["abc", "axyc"]),
        (r"a\Sc", &["axc", "aCHc"], &["a c"]),
        ("k", &["K", "\u{212a}"], &["x"]),
        ("i", &["I", "ı"], &["l"]),
        ("[s]", &["S", "ſ"], &["z"]),
        ("žluť", &["ŽLUŤ"], &["zlut"]),
        ("a{2,3}b", &["aab"], &["ab"]),
        ("xa{,1}b", &["xb", "xab"], &["xaab"]),
        ("[]x]y", &["]y", "Xy"], &["ay"]),
        ("[a-f0-9]+z", &["09AFz"], &["gz"]),
        (r"a\.b\$\(\{", &["a.b$({"], &["axb$({"]),
        ("a]}b", &["a]}b"], &["ab"]),
        ("[[:digit:]]x", &["1x"], &["žx"]),
        ("[.*$]x", &["*x", "$x"], &["ax"]),
        (r"[\.]x", &["\\x", ".x"], &["ax"]),
    ];
    for (pattern, hits, misses) in cases {
        hits.iter().for_each(|line| assert!(matches(pattern, line.as_bytes()), "{pattern:?} misses {line:?}"));
        misses.iter().for_each(|line| assert!(!matches(pattern, line.as_bytes()), "{pattern:?} matches {line:?}"));
    }
    assert!(matches("a.c", b"a\xffc"));
    assert!(matches("acme", b"ac\0me"), "a NUL byte must not split a name");
}

#[test]
fn a_nul_is_a_character_too() {
    let stands_for_a_character =
        [("a.b", &b"a\0b"[..]), ("a[^x]b", b"a\0b"), (r"a\Wb", b"a\0b"), (r"a\Sb", b"a\0b"), ("a[[:cntrl:]]b", b"a\0b"), ("^.{3}$", b"a\0b")];
    let separates_words = [(r"\bacme", &b"x\0acme"[..]), (r"acme\b", b"acme\0x"), ("(^|[^a-z])acme", b"x\0acme"), ("acme([^a-z]|$)", b"acme\0x")];
    for (pattern, line) in stands_for_a_character.into_iter().chain(separates_words) {
        assert!(matches(pattern, line), "{pattern:?} misses {:?}", line.escape_ascii().to_string());
    }
    assert!(!matches("^acme$", b"x\0acme") && !matches("a.c", b"a\0\0\0c"));
}

#[test]
fn refused_patterns() {
    let cases: &[(&str, &[&str])] = &[
        ("repetition after parentheses", &["(ab)+", "(ab){2}", "(^a){2,}", "(ab)*c"]),
        ("parentheses inside parentheses", &["((a)b)", "(a|(b))"]),
        ("two repetitions", &["a+?", "a**", "a{2}{3}"]),
        ("^ that is not at the start", &["a^b", "^^a", "a|b^", "(a^)", "a(^|b)", "a?(^|b)c", "^a(^$)"]),
        ("$ that is not at the end", &["$a", "a$b", "a$$", "(a$b)", "$^", "(b|$)c", "(^$)a"]),
        (r"\b that is not at the start", &[r"a\bc", r"(\bfoo)", r"(foo\b)", r"^\bfoo", r"foo\b$", r"a\b\b", r"\b\bfoo"]),
        (r"\b that does not stand beside", &[r"\b", r"\b-a", r"\ba+", r"a?\b", r"\b[a-z]", r"\b(foo|bar)", r"(foo|bar)\b", r"\b.", r"\b|a"]),
        ("repeats an anchor", &["a$*", r"a\b+", "a$+"]),
        ("repetition with nothing before it", &["*", "+a", "^*", "a|*b", "(?i)a", "(*a)", "{2}", r"\b*"]),
        ("a { that does not start a repetition", &["a{", "a{x}", "a{1", "a{2,1}", "a{1001}", "a{99999999999999999999}", "a{,}", "a{}"]),
        ("empty alternative or empty parentheses", &["a|", "|a", "a||b", "()", "(|a)", "(a|)b"]),
        ("without its", &["(", "(a", "(a|", "(^", "a)", "a)(", "[a", "[", "[]", "[^]", "[[:alpha:"]),
        ("ends in a backslash", &["a\\"]),
        ("back-reference", &[r"(a)\1"]),
        (r"\< or \>", &[r"\<a", r"a\>"]),
        ("backslash before a character that needs none", &[r"\d", r"\x41", r"\pL", r"\A", r"\Ba", r"a\`", r"a\'", r"\n", r"\0", "\\ž"]),
        ("equivalence class or a collating symbol", &["[[=a=]]", "[[.a.]]"]),
        ("class with an unknown name", &["[[:foo:]]"]),
        ("outer brackets", &["[:alpha:]"]),
        ("range that is not within", &["[ -~]", "[z-a]", "[A-z]", "[a-Z]", "[+-9]", "[a-c-e]", "[[:alpha:]-z]", "[a-ž]", "[0-[:digit:]]"]),
        ("outside ASCII inside brackets", &["[ž]", "[^aé]"]),
        ("matches every line", &["a*", "^", "$", "a|^", "(^|a)", ".*", "^.*$", "a?b*", "(^|x)a*", "^$|.", "a{0}", "x|a{0,3}"]),
    ];
    for (reason, patterns) in cases {
        for pattern in *patterns {
            match usable(pattern) {
                Err(given) => assert!(given.contains(reason), "{pattern:?} is refused because {given:?}"),
                Ok(_) => panic!("{pattern:?} is accepted"),
            }
        }
    }
    assert!(matches!(Pattern::parse(""), Err("it is empty")));
    assert!(matches!(Pattern::parse("a\0"), Err("it has a newline or a NUL character")));
}

#[test]
fn patterns_beyond_the_memory_limits_are_refused() {
    let heavy: Vec<Pattern> = (0..2000).map(|i| usable(&format!("x{i}.{{1000}}y")).unwrap()).collect();
    assert!(Patterns::join(&[(String::new(), heavy)]).is_none());
}
