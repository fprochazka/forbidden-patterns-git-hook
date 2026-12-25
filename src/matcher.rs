//! Searches single lines for all patterns at once.

use crate::pattern::{Pattern, Refusal, is_space};
use regex_automata::hybrid::LazyStateID;
use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::nfa::thompson;
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input};

/// The default of 2 MB is enough for correct results, but a list with many counted patterns clears it again and again.
const CACHE_BYTES: usize = 32 << 20;
const NFA_BYTES: usize = 64 << 20;

/// Every pattern of a patterns file, in one automaton.
pub struct Patterns {
    dfa: DFA,
}

#[derive(Debug)]
pub enum Unusable {
    /// No line holds a pattern.
    Empty,
    /// The numbers of the lines that cannot be used, with the reasons.
    Refused(Vec<(usize, Refusal)>),
    /// Each pattern is fine, but all of them together do not fit into the limits.
    TooLarge,
}

fn build<'a>(patterns: impl IntoIterator<Item = &'a Pattern>) -> Result<Option<DFA>, Refusal> {
    let all = patterns.into_iter().map(|p| Ok(format!("(?:{})", p.translate()?))).collect::<Result<Vec<_>, Refusal>>()?.join("|");
    Ok(DFA::builder()
        .configure(DFA::config().cache_capacity(CACHE_BYTES))
        .syntax(syntax::Config::new().utf8(false))
        .thompson(thompson::Config::new().utf8(false).nfa_size_limit(Some(NFA_BYTES)))
        .build(&all)
        .ok())
}

/// Finds a pattern such as `z*`, which would block every commit: it matches an empty line, every ASCII character alone, a
/// character outside ASCII, a stray byte, and a line with all of them.
fn matches_every_line(pattern: &Pattern) -> Result<bool, Refusal> {
    if !pattern.can_be_empty() {
        return Ok(false);
    }
    let patterns = Patterns { dfa: build([pattern])?.ok_or("it needs more memory than the program allows")? };
    let mut matcher = patterns.matcher();
    let mut samples: Vec<Vec<u8>> = (1..128u8).filter(|b| *b != b'\n').map(|b| vec![b]).collect();
    samples.push("ž".into());
    samples.push(vec![0xFF]);
    samples.push(samples.concat());
    samples.push(vec![]);
    for sample in &samples {
        if !matcher.is_match(sample).map_err(|_| "it cannot be searched for")? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Patterns {
    /// Reads a patterns file: one pattern per line, without blank lines and lines that start with `#`.
    pub fn read(file: &[u8]) -> Result<Patterns, Unusable> {
        let (mut good, mut refused) = (vec![], vec![]);
        for (i, line) in file.split(|b| *b == b'\n').enumerate() {
            if line.iter().find(|b| !is_space(**b)).is_none_or(|b| *b == b'#') {
                continue;
            }
            let usable = Pattern::parse(line).and_then(|pattern| if matches_every_line(&pattern)? { Err("it matches every line") } else { Ok(pattern) });
            match usable {
                Ok(pattern) => good.push(pattern),
                Err(reason) => refused.push((i + 1, reason)),
            }
        }
        if !refused.is_empty() {
            return Err(Unusable::Refused(refused));
        }
        if good.is_empty() {
            return Err(Unusable::Empty);
        }
        match build(&good) {
            Ok(Some(dfa)) => Ok(Patterns { dfa }),
            _ => Err(Unusable::TooLarge),
        }
    }

    /// Every thread needs its own matcher, because the automaton is built while it runs.
    pub fn matcher(&self) -> Matcher<'_> {
        Matcher { dfa: &self.dfa, cache: self.dfa.create_cache() }
    }
}

/// The search stopped without an answer. The settings of the automaton rule it out; the caller has to block all the same.
#[derive(Debug, PartialEq, Eq)]
pub struct GaveUp;

pub struct Matcher<'a> {
    dfa: &'a DFA,
    cache: Cache,
}

/// The state of the search in one line, which can arrive in pieces.
#[derive(Clone, Copy)]
pub struct Line {
    state: LazyStateID,
    found: bool,
}

impl Matcher<'_> {
    pub fn start(&mut self) -> Result<Line, GaveUp> {
        let state = self.dfa.start_state_forward(&mut self.cache, &Input::new(b"").anchored(Anchored::No)).map_err(|_| GaveUp)?;
        Ok(Line { state, found: false })
    }

    /// Reads the next bytes of the line. NUL bytes are left out, so that they cannot split a name.
    pub fn feed(&mut self, line: &mut Line, bytes: &[u8]) -> Result<(), GaveUp> {
        if line.found {
            return Ok(());
        }
        let mut state = line.state;
        for &b in bytes {
            if b == 0 {
                continue;
            }
            state = self.dfa.next_state(&mut self.cache, state, b).map_err(|_| GaveUp)?;
            if state.is_tagged() {
                if state.is_match() {
                    line.found = true;
                    return Ok(());
                }
                if state.is_quit() {
                    return Err(GaveUp);
                }
            }
        }
        line.state = state;
        Ok(())
    }

    pub fn end(&mut self, line: Line) -> Result<bool, GaveUp> {
        if line.found {
            return Ok(true);
        }
        Ok(self.dfa.next_eoi_state(&mut self.cache, line.state).map_err(|_| GaveUp)?.is_match())
    }

    pub fn is_match(&mut self, text: &[u8]) -> Result<bool, GaveUp> {
        let mut line = self.start()?;
        self.feed(&mut line, text)?;
        self.end(line)
    }
}
