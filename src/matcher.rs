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

fn build<'a>(patterns: impl IntoIterator<Item = &'a Pattern>, cache_bytes: usize) -> Result<Option<DFA>, Refusal> {
    let all = patterns.into_iter().map(|p| Ok(format!("(?:{})", p.translate()?))).collect::<Result<Vec<_>, Refusal>>()?.join("|");
    Ok(DFA::builder()
        .configure(DFA::config().cache_capacity(cache_bytes))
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
    let patterns = Patterns { dfa: build([pattern], CACHE_BYTES)?.ok_or("it needs more memory than the program allows")? };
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
        Patterns::read_with(file, CACHE_BYTES)
    }

    pub(crate) fn read_with(file: &[u8], cache_bytes: usize) -> Result<Patterns, Unusable> {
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
        match build(&good, cache_bytes) {
            Ok(Some(dfa)) => Ok(Patterns { dfa }),
            _ => Err(Unusable::TooLarge),
        }
    }

    /// Every thread needs its own matcher, because the automaton is built while it runs.
    pub fn matcher(&self) -> Matcher<'_> {
        Matcher { dfa: &self.dfa, cache: self.dfa.create_cache(), cache_with_nul: None }
    }
}

/// The search stopped without an answer. The settings of the automaton rule it out; the caller has to block all the same.
#[derive(Debug, PartialEq, Eq)]
pub struct GaveUp;

/// Finds a line when a pattern matches it either without its NUL bytes or with them. Without them, a NUL cannot split a name.
/// With them, it is a character, as in grep, and stands between two words.
pub struct Matcher<'a> {
    dfa: &'a DFA,
    cache: Cache,
    /// The search with NUL bytes needs a cache of its own: when a cache is full, it keeps only the state of the search that
    /// filled it.
    cache_with_nul: Option<Cache>,
}

/// The state of the search in one line, which can arrive in pieces.
#[derive(Clone, Copy)]
pub struct Line {
    state: LazyStateID,
    /// The second search, from the first NUL of the line on.
    with_nul: Option<LazyStateID>,
    found: bool,
}

/// Why `step` stopped.
enum Stop {
    Match,
    Nul(usize),
    End,
}

/// Moves the state over the bytes until a match, or until a NUL unless `keep_nul` makes it a byte like the others.
fn step(dfa: &DFA, cache: &mut Cache, state: &mut LazyStateID, bytes: &[u8], keep_nul: bool) -> Result<Stop, GaveUp> {
    let mut now = *state;
    for (at, &b) in bytes.iter().enumerate() {
        if b == 0 && !keep_nul {
            *state = now;
            return Ok(Stop::Nul(at));
        }
        now = dfa.next_state(cache, now, b).map_err(|_| GaveUp)?;
        if now.is_tagged() {
            if now.is_match() {
                return Ok(Stop::Match);
            }
            if now.is_quit() {
                return Err(GaveUp);
            }
        }
    }
    *state = now;
    Ok(Stop::End)
}

fn matches_at_end(dfa: &DFA, cache: &mut Cache, state: LazyStateID) -> Result<bool, GaveUp> {
    Ok(dfa.next_eoi_state(cache, state).map_err(|_| GaveUp)?.is_match())
}

impl Matcher<'_> {
    /// How often the two caches were full and started again.
    #[cfg(test)]
    pub(crate) fn clear_counts(&self) -> (usize, usize) {
        (self.cache.clear_count(), self.cache_with_nul.as_ref().map_or(0, Cache::clear_count))
    }

    pub fn start(&mut self) -> Result<Line, GaveUp> {
        let state = self.dfa.start_state_forward(&mut self.cache, &Input::new(b"").anchored(Anchored::No)).map_err(|_| GaveUp)?;
        Ok(Line { state, with_nul: None, found: false })
    }

    /// Reads the next bytes of a line that is too long to be read at once.
    pub fn feed(&mut self, line: &mut Line, bytes: &[u8]) -> Result<(), GaveUp> {
        if line.found {
            return Ok(());
        }
        let (mut at, mut unread_with_nul) = (0, 0);
        loop {
            match step(self.dfa, &mut self.cache, &mut line.state, &bytes[at..], false)? {
                Stop::Match => {
                    line.found = true;
                    return Ok(());
                }
                Stop::Nul(n) => {
                    at += n;
                    if line.with_nul.is_none() {
                        // Up to here both searches are the same.
                        self.cache_with_nul = Some(self.cache.clone());
                        line.with_nul = Some(line.state);
                        unread_with_nul = at;
                    }
                    at += 1;
                }
                Stop::End => break,
            }
        }
        if let (Some(state), Some(cache)) = (&mut line.with_nul, &mut self.cache_with_nul) {
            line.found = matches!(step(self.dfa, cache, state, &bytes[unread_with_nul..], true)?, Stop::Match);
        }
        Ok(())
    }

    pub fn end(&mut self, line: Line) -> Result<bool, GaveUp> {
        if line.found || matches_at_end(self.dfa, &mut self.cache, line.state)? {
            return Ok(true);
        }
        match (line.with_nul, &mut self.cache_with_nul) {
            (Some(state), Some(cache)) => matches_at_end(self.dfa, cache, state),
            _ => Ok(false),
        }
    }

    /// Searches a whole line. One with a NUL is read twice, which costs less than a copy of the cache.
    pub fn is_match(&mut self, text: &[u8]) -> Result<bool, GaveUp> {
        let mut state = self.start()?.state;
        let (mut rest, mut has_nul) = (text, false);
        loop {
            match step(self.dfa, &mut self.cache, &mut state, rest, false)? {
                Stop::Match => return Ok(true),
                Stop::Nul(n) => (rest, has_nul) = (&rest[n + 1..], true),
                Stop::End => break,
            }
        }
        if matches_at_end(self.dfa, &mut self.cache, state)? {
            return Ok(true);
        }
        if !has_nul {
            return Ok(false);
        }
        let mut state = self.start()?.state;
        Ok(matches!(step(self.dfa, &mut self.cache, &mut state, text, true)?, Stop::Match) || matches_at_end(self.dfa, &mut self.cache, state)?)
    }
}
