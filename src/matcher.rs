//! Searches single lines for all patterns at once.

use crate::pattern::{Pattern, Refusal};
use regex_automata::hybrid::LazyStateID;
use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::nfa::thompson;
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input, PatternID};

/// The default of 2 MB is enough for correct results, but a list with many counted patterns clears it again and again.
const CACHE_BYTES: usize = 32 << 20;
const NFA_BYTES: usize = 64 << 20;

/// The patterns of all groups, in one automaton.
pub struct Patterns {
    dfa: DFA,
    names: Vec<String>,
}

fn build(groups: &[&[Pattern]], cache_bytes: usize) -> Result<Option<DFA>, Refusal> {
    let one = |group: &&[Pattern]| Ok(group.iter().map(|p| Ok(format!("(?:{})", p.translate()?))).collect::<Result<Vec<_>, Refusal>>()?.join("|"));
    let all = groups.iter().map(one).collect::<Result<Vec<_>, Refusal>>()?;
    Ok(DFA::builder()
        .configure(DFA::config().cache_capacity(cache_bytes))
        .syntax(syntax::Config::new().utf8(false))
        .thompson(thompson::Config::new().utf8(false).nfa_size_limit(Some(NFA_BYTES)))
        // The automaton says which of its expressions matched, so the group of a hit costs nothing.
        .build_many(&all)
        .ok())
}

/// Finds a pattern such as `z*`, which would block every commit: it matches an empty line, every ASCII character alone, a
/// character outside ASCII, a stray byte, and a line with all of them.
fn matches_every_line(pattern: &[Pattern; 1]) -> Result<bool, Refusal> {
    if !pattern[0].can_be_empty() {
        return Ok(false);
    }
    let patterns = Patterns { dfa: build(&[pattern], CACHE_BYTES)?.ok_or("it needs more memory than the program allows")?, names: vec![] };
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

/// Reads one pattern and refuses it when the hook could not work with it.
pub fn usable(text: &str) -> Result<Pattern, Refusal> {
    let pattern = [Pattern::parse(text)?];
    if matches_every_line(&pattern)? {
        return Err("it matches every line");
    }
    let [pattern] = pattern;
    Ok(pattern)
}

impl Patterns {
    /// Puts all groups into one automaton, each with its name. None when the patterns do not fit into the limits.
    pub fn join(groups: &[(String, Vec<Pattern>)]) -> Option<Patterns> {
        Patterns::join_with(groups, CACHE_BYTES)
    }

    pub(crate) fn join_with(groups: &[(String, Vec<Pattern>)], cache_bytes: usize) -> Option<Patterns> {
        let patterns: Vec<&[Pattern]> = groups.iter().map(|(_, patterns)| &patterns[..]).collect();
        let dfa = build(&patterns, cache_bytes).ok().flatten()?;
        Some(Patterns { dfa, names: groups.iter().map(|(name, _)| name.clone()).collect() })
    }

    pub fn name(&self, group: PatternID) -> &str {
        self.names.get(group.as_usize()).map_or("", String::as_str)
    }

    /// Every thread needs its own matcher, because the automaton is built while it runs.
    pub fn matcher(&self) -> Matcher<'_> {
        Matcher { patterns: self, dfa: &self.dfa, cache: self.dfa.create_cache(), cache_with_nul: None }
    }
}

/// The search stopped without an answer. The settings of the automaton rule it out; the caller has to block all the same.
#[derive(Debug, PartialEq, Eq)]
pub struct GaveUp;

/// Finds a line when a pattern matches it either without its NUL bytes or with them. Without them, a NUL cannot split a name.
/// With them, it is a character, as in grep, and stands between two words.
pub struct Matcher<'a> {
    patterns: &'a Patterns,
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
    found: Option<PatternID>,
}

/// Why `step` stopped.
enum Stop {
    Match(PatternID),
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
                return Ok(Stop::Match(dfa.match_pattern(cache, now, 0)));
            }
            if now.is_quit() {
                return Err(GaveUp);
            }
        }
    }
    *state = now;
    Ok(Stop::End)
}

fn match_at_end(dfa: &DFA, cache: &mut Cache, state: LazyStateID) -> Result<Option<PatternID>, GaveUp> {
    let end = dfa.next_eoi_state(cache, state).map_err(|_| GaveUp)?;
    Ok(end.is_match().then(|| dfa.match_pattern(cache, end, 0)))
}

impl<'a> Matcher<'a> {
    pub fn name(&self, group: PatternID) -> &'a str {
        self.patterns.name(group)
    }

    /// How often the two caches were full and started again.
    #[cfg(test)]
    pub(crate) fn clear_counts(&self) -> (usize, usize) {
        (self.cache.clear_count(), self.cache_with_nul.as_ref().map_or(0, Cache::clear_count))
    }

    pub fn start(&mut self) -> Result<Line, GaveUp> {
        let state = self.dfa.start_state_forward(&mut self.cache, &Input::new(b"").anchored(Anchored::No)).map_err(|_| GaveUp)?;
        Ok(Line { state, with_nul: None, found: None })
    }

    /// Reads the next bytes of a line that is too long to be read at once.
    pub fn feed(&mut self, line: &mut Line, bytes: &[u8]) -> Result<(), GaveUp> {
        if line.found.is_some() {
            return Ok(());
        }
        let (mut at, mut unread_with_nul) = (0, 0);
        loop {
            match step(self.dfa, &mut self.cache, &mut line.state, &bytes[at..], false)? {
                Stop::Match(group) => {
                    line.found = Some(group);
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
        if let (Some(state), Some(cache)) = (&mut line.with_nul, &mut self.cache_with_nul)
            && let Stop::Match(group) = step(self.dfa, cache, state, &bytes[unread_with_nul..], true)?
        {
            line.found = Some(group);
        }
        Ok(())
    }

    /// The group whose pattern matches the line, if there is one.
    pub fn end(&mut self, line: Line) -> Result<Option<PatternID>, GaveUp> {
        if line.found.is_some() {
            return Ok(line.found);
        }
        let found = match_at_end(self.dfa, &mut self.cache, line.state)?;
        match (found, line.with_nul, &mut self.cache_with_nul) {
            (None, Some(state), Some(cache)) => match_at_end(self.dfa, cache, state),
            _ => Ok(found),
        }
    }

    /// Searches a whole line. One with a NUL is read twice, which costs less than a copy of the cache.
    pub fn find(&mut self, text: &[u8]) -> Result<Option<PatternID>, GaveUp> {
        let mut state = self.start()?.state;
        let (mut rest, mut has_nul) = (text, false);
        loop {
            match step(self.dfa, &mut self.cache, &mut state, rest, false)? {
                Stop::Match(group) => return Ok(Some(group)),
                Stop::Nul(n) => (rest, has_nul) = (&rest[n + 1..], true),
                Stop::End => break,
            }
        }
        let found = match_at_end(self.dfa, &mut self.cache, state)?;
        if found.is_some() || !has_nul {
            return Ok(found);
        }
        let mut state = self.start()?.state;
        match step(self.dfa, &mut self.cache, &mut state, text, true)? {
            Stop::Match(group) => Ok(Some(group)),
            _ => match_at_end(self.dfa, &mut self.cache, state),
        }
    }

    pub fn is_match(&mut self, text: &[u8]) -> Result<bool, GaveUp> {
        Ok(self.find(text)?.is_some())
    }
}
