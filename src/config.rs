//! The settings: one file, checked when the server starts.
//!
//! The defaults stand in `config/pensum.yaml`, which is built into the program. A file named in
//! `PENSUM_CONFIG_PATH` replaces the sections it contains. The file gives the names; what the program does with a
//! link or a state follows from the part it plays there.

use crate::error::ToolError;
use anyhow::{Context, Result, anyhow};
use indexmap::IndexMap;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

const BUILT_IN: &str = include_str!("../config/pensum.yaml");

/// Names the file with the settings that differ from the built-in ones.
pub const CONFIG_PATH_VAR: &str = "PENSUM_CONFIG_PATH";

/// What an item has whatever its kind, the arguments beside it, and the columns the search table keeps for itself. No
/// field or link can bear one of these names.
const TAKEN: [&str; 20] = [
    "id",
    "kind",
    "title",
    "state",
    "priority",
    "project",
    "memories",
    "memory",
    "reason",
    "comments",
    "text",
    "questions",
    "remove",
    "old",
    "new",
    "give_back",
    "old_texts",
    "limit",
    "rank",
    "rowid",
];

/// What is not a kind but is made, read and changed like an item: the top of everything that belongs to one piece of
/// work.
pub const PROJECT: &str = "project";

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub db_path: PathBuf,
    pub model: Model,
    pub kinds: IndexMap<String, Kind>,
    pub links: Links,
    pub states: States,
    /// What each level means; the smallest is the most urgent.
    pub priorities: BTreeMap<i64, String>,
    pub gates: Vec<Gate>,
}

/// The file as it is written: every section may be left out.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sections {
    listen: Option<SocketAddr>,
    db_path: Option<PathBuf>,
    model: Option<Model>,
    kinds: Option<IndexMap<String, Kind>>,
    links: Option<Links>,
    states: Option<States>,
    priorities: Option<BTreeMap<i64, String>>,
    gates: Option<Vec<Gate>>,
}

/// Where the model lies that makes the vectors by which items are found.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub folder: PathBuf,
    /// The library that runs it.
    pub runtime: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub help: String,
    /// The kinds that can stand in one of this kind. None: the kind is work.
    #[serde(default)]
    pub holds: Vec<String>,
    pub fields: IndexMap<String, Field>,
}

impl Kind {
    /// Whether it only organises others and has no work of its own.
    pub fn organises(&self) -> bool {
        !self.holds.is_empty()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    /// What it tells. A field of another kind with the same word is the counterpart of this one.
    pub about: String,
    pub help: String,
    /// Whether it is known only when the work is done.
    #[serde(default)]
    pub at_end: bool,
    /// Whether it holds several single words instead of a text.
    #[serde(default)]
    pub list: bool,
    /// Names that no field has. Who gives one of them is told that this field is meant.
    #[serde(default)]
    pub instead_of: Vec<String>,
    /// What each of its words must be.
    pub rule: Option<Rule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// The full hash of a commit.
    CommitHash,
}

impl Field {
    /// Refuses a text that the field cannot hold.
    pub fn check(&self, name: &str, text: &str) -> Result<(), ToolError> {
        let words: Vec<&str> = text.lines().filter(|word| !word.is_empty()).collect();
        let refuse = |wrong: Vec<&str>, why: &str| match wrong.as_slice() {
            [] => Ok(()),
            wrong => Err(ToolError::invalid_value(
                name,
                format!("'{}' {why}", wrong.join("', '")),
            )),
        };
        if self.list {
            let wrong = words.iter().filter(|w| w.contains(char::is_whitespace));
            refuse(
                wrong.copied().collect(),
                "is not one word. Give each as an entry of the list",
            )?;
        }
        match self.rule {
            None => Ok(()),
            Some(Rule::CommitHash) => {
                let whole = |word: &&&str| {
                    matches!(word.len(), 40 | 64)
                        && word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                };
                let wrong: Vec<&str> = words.iter().filter(|w| !whole(w)).copied().collect();
                let call = format!("git rev-parse {}", wrong.join(" "));
                refuse(
                    wrong,
                    &format!(
                        "is not the full hash of a commit, which has 40 or 64 hexadecimal digits. This shows it: {call}"
                    ),
                )
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Links {
    /// From an item to what must be finished before it can start.
    pub order: Link,
    /// From an item to the one it stands in.
    pub place: Link,
}

/// The name of a link, and what it is called from its other end.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub name: String,
    pub back: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct States {
    /// The state of a new item.
    pub new: String,
    /// The state in which somebody works on it.
    pub held: String,
    /// Finished, and done.
    pub done: String,
    /// Finished, because it is not needed.
    pub dropped: String,
    /// Every state, with those an item may go to next.
    pub ways: IndexMap<String, Vec<String>>,
}

impl States {
    pub fn names(&self) -> Vec<&str> {
        self.ways.keys().map(String::as_str).collect()
    }

    /// Those in which something is still to be done.
    pub fn unfinished(&self) -> Vec<String> {
        let names = self.ways.keys().filter(|state| !self.is_finished(state));
        names.cloned().collect()
    }

    pub fn is_finished(&self, state: &str) -> bool {
        state == self.done || state == self.dropped
    }

    pub fn ways_from(&self, state: &str) -> &[String] {
        self.ways.get(state).map_or(&[], Vec::as_slice)
    }
}

/// What an item of these kinds must have to be in a state.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// None: in every state, from the first moment on.
    pub state: Option<String>,
    pub kinds: Vec<String>,
    pub needs: Vec<Need>,
    pub why: String,
}

/// One thing that a gate asks for.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    untagged,
    deny_unknown_fields,
    expecting = "a need is a name, { every: <link>, in: [<states>] } or { some: <link>, in: [<states>] }"
)]
pub enum Need {
    /// A field of the kind that is filled, a link of which there is at least one, or what every kind can have.
    Name(String),
    /// All that this link leads to is in one of these states.
    Every {
        every: String,
        #[serde(rename = "in")]
        states: Vec<String>,
    },
    /// At least one that this link leads to is in one of these states.
    Some {
        some: String,
        #[serde(rename = "in")]
        states: Vec<String>,
    },
}

impl Need {
    /// The name of what it is about.
    pub fn subject(&self) -> &String {
        match self {
            Self::Name(name) => name,
            Self::Every { every, .. } => every,
            Self::Some { some, .. } => some,
        }
    }
}

/// What a gate can ask of every kind: the title, the memories that hold for the item, and the reason given with the
/// change into the state it is in; and of every kind that is work, the priority.
pub const TITLE: &str = "title";
pub const PRIORITY: &str = "priority";
pub const MEMORIES: &str = "memories";
/// What stands in it, for one who may know no store of memories.
pub const MEMORIES_HELP: &str = "The few rules nearest to it, whose links lead to the rest, so that whoever works on it \
    reads them first, and it is found when one of them changes: the ids of memories, or, without a store of memories, \
    the places where the rules are written down, without spaces, such as docs/payments.md. When you know of none, ask \
    which hold";
pub const REASON: &str = "reason";

impl Default for Config {
    fn default() -> Self {
        Self::from_text("").expect("the built-in settings are valid")
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        match std::env::var_os(CONFIG_PATH_VAR) {
            Some(path) => Self::from_file(Path::new(&path)),
            None => Ok(Self::default()),
        }
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        let named = || format!("settings file {}", path.display());
        let text = std::fs::read_to_string(path).with_context(named)?;
        Self::from_text(&text).with_context(named)
    }

    /// The built-in settings with the sections this text has in place of theirs.
    pub fn from_text(text: &str) -> Result<Self> {
        // Read as plain YAML first: that refuses a name that stands twice, of which the last would count otherwise.
        serde_yaml::from_str::<serde_yaml::Value>(text)?;
        // An empty text, or one of comments only, changes nothing.
        let own: Sections = serde_yaml::from_str::<Option<Sections>>(text)?.unwrap_or_default();
        let base: Sections = serde_yaml::from_str(BUILT_IN)?;
        fn section<T>(own: Option<T>, built_in: Option<T>) -> T {
            own.or(built_in)
                .expect("the built-in settings have every section")
        }
        let config = Self {
            listen: section(own.listen, base.listen),
            db_path: section(own.db_path, base.db_path),
            model: section(own.model, base.model),
            kinds: section(own.kinds, base.kinds),
            links: section(own.links, base.links),
            states: section(own.states, base.states),
            priorities: section(own.priorities, base.priorities),
            gates: section(own.gates, base.gates),
        };
        config.check().map_err(|wrong| wrong.at_its_line(text))?;
        Ok(config)
    }

    fn check(&self) -> Result<(), Wrong> {
        self.check_kinds()?;
        self.check_links()?;
        self.check_states()?;
        if self.priorities.is_empty() {
            return Err(Wrong::new(&["priorities"], "", "there is no priority"));
        }
        self.check_gates()
    }

    fn check_kinds(&self) -> Result<(), Wrong> {
        for (name, kind) in &self.kinds {
            let wrong = |keys: &[&str], word: &str, why: String| {
                Err(Wrong::new(
                    &[&["kinds", name.as_str()], keys].concat(),
                    word,
                    why,
                ))
            };
            if !is_name(name) {
                return wrong(&[], "", not_a_name(name));
            }
            if name == PROJECT {
                return wrong(
                    &[],
                    "",
                    format!("'{name}' cannot be a kind: it is what holds all"),
                );
            }
            if let Some(held) = kind.holds.iter().find(|k| !self.kinds.contains_key(*k)) {
                return wrong(
                    &["holds"],
                    held,
                    format!("'{name}' holds '{held}', which is no kind"),
                );
            }
            for (field, definition) in &kind.fields {
                let at = ["fields", field.as_str()];
                if !is_name(field) {
                    return wrong(&at, "", not_a_name(field));
                }
                if TAKEN.contains(&field.as_str()) {
                    return wrong(
                        &at,
                        "",
                        format!("'{field}' cannot be a field: every item has that already"),
                    );
                }
                let same = self.kinds.values().filter_map(|k| k.fields.get(field));
                if same.into_iter().any(|other| other.list != definition.list) {
                    return wrong(
                        &at,
                        "",
                        format!("'{field}' is a list in one kind and a text in another"),
                    );
                }
                let is_field = |name: &&String| self.owners(name).next().is_some();
                if let Some(other) = definition.instead_of.iter().find(is_field) {
                    return wrong(
                        &at,
                        other,
                        format!("'{field}' cannot stand for '{other}', which is a field itself"),
                    );
                }
            }
        }
        for organises in [true, false] {
            if !self.kinds.values().any(|k| k.organises() == organises) {
                let sort = if organises {
                    "holds others"
                } else {
                    "is work and holds none"
                };
                return Err(Wrong::new(
                    &["kinds"],
                    "",
                    format!("there is no kind that {sort}"),
                ));
            }
        }
        Ok(())
    }

    fn check_links(&self) -> Result<(), Wrong> {
        let Links { order, place } = &self.links;
        let mut seen = BTreeSet::new();
        for (part, key, name) in [
            ("order", "name", &order.name),
            ("order", "back", &order.back),
            ("place", "name", &place.name),
            ("place", "back", &place.back),
        ] {
            let taken = TAKEN.contains(&name.as_str())
                || self.kinds.values().any(|k| k.fields.contains_key(name));
            let why = if !is_name(name) {
                not_a_name(name)
            } else if taken || !seen.insert(name) {
                format!("'{name}' is the name of something else already")
            } else {
                continue;
            };
            return Err(Wrong::new(&["links", part, key], "", why));
        }
        Ok(())
    }

    fn check_states(&self) -> Result<(), Wrong> {
        let states = &self.states;
        let parts = [
            ("new", &states.new),
            ("held", &states.held),
            ("done", &states.done),
            ("dropped", &states.dropped),
        ];
        let mut seen = BTreeSet::new();
        for (part, state) in parts {
            let why = if !states.ways.contains_key(state) {
                format!("the state '{state}' is not in 'ways'")
            } else if !seen.insert(state) {
                format!("the state '{state}' plays two parts")
            } else {
                continue;
            };
            return Err(Wrong::new(&["states", part], "", why));
        }
        for (from, to) in &states.ways {
            if let Some(unknown) = to.iter().find(|s| !states.ways.contains_key(*s)) {
                return Err(Wrong::new(
                    &["states", "ways", from],
                    unknown,
                    format!("'{from}' leads to '{unknown}', which is no state"),
                ));
            }
        }
        // What organises others goes from the first state to a finished one when all it holds is finished, and back
        // when something in it is not finished any more.
        for (from, to) in [
            (&states.new, &states.held),
            (&states.new, &states.done),
            (&states.new, &states.dropped),
            (&states.held, &states.done),
            (&states.done, &states.new),
            (&states.dropped, &states.new),
        ] {
            if !states.ways_from(from).contains(to) {
                return Err(Wrong::new(
                    &["states", "ways", from],
                    "",
                    format!("no way leads from '{from}' to '{to}'"),
                ));
            }
        }
        Ok(())
    }

    fn check_gates(&self) -> Result<(), Wrong> {
        for (number, gate) in self.gates.iter().enumerate() {
            let wrong = |word: &str, why: String| {
                Err(Wrong {
                    entry: Some(number),
                    ..Wrong::new(&["gates"], word, why)
                })
            };
            let linked = gate.needs.iter().flat_map(|need| match need {
                Need::Name(_) => &[],
                Need::Every { states, .. } | Need::Some { states, .. } => states.as_slice(),
            });
            let mut states = gate.state.iter().chain(linked);
            if let Some(unknown) = states.find(|state| !self.states.ways.contains_key(*state)) {
                return wrong(unknown, format!("'{unknown}' is no state"));
            }
            for kind in &gate.kinds {
                let Some(definition) = self.kinds.get(kind) else {
                    return wrong(kind, format!("'{kind}' is no kind"));
                };
                let Links { order, place } = &self.links;
                let is_link = |name: &String| {
                    [&order.name, &order.back, &place.name].contains(&name)
                        || (*name == place.back && definition.organises())
                };
                let known = |need: &&Need| match need {
                    Need::Name(name) => {
                        [TITLE, MEMORIES, REASON].contains(&name.as_str())
                            || (name == PRIORITY && !definition.organises())
                            || definition.fields.contains_key(name)
                            || is_link(name)
                    }
                    Need::Every { every: link, .. } | Need::Some { some: link, .. } => {
                        is_link(link)
                    }
                };
                if let Some(need) = gate.needs.iter().find(|need| !known(need)) {
                    let name = need.subject();
                    let what = match need {
                        Need::Name(_) => "",
                        _ => "the link ",
                    };
                    return wrong(
                        name,
                        format!(
                            "a gate asks {} for {what}'{name}', which it does not have",
                            a(kind)
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    /// The gates that an item of a kind has to meet in a state.
    pub fn gates_of<'a>(&'a self, kind: &'a str, state: &'a str) -> impl Iterator<Item = &'a Gate> {
        self.gates.iter().filter(move |gate| {
            gate.state.as_deref().is_none_or(|asked| asked == state)
                && gate.kinds.iter().any(|asked| asked == kind)
        })
    }

    pub fn kind(&self, name: &str) -> Result<&Kind> {
        self.kinds.get(name).ok_or_else(|| {
            let names: Vec<&String> = self.kinds.keys().collect();
            ToolError::invalid_value(
                "kind",
                format!("'{name}' is no kind; the kinds are {names:?}"),
            )
            .into()
        })
    }

    /// Every priority with what it means.
    pub fn levels(&self) -> String {
        let levels = self.priorities.iter();
        let levels: Vec<String> = levels
            .map(|(level, why)| format!("{level}: {why}"))
            .collect();
        levels.join("; ")
    }

    /// The kinds that are work, which somebody claims.
    pub fn work_kinds(&self) -> Vec<String> {
        self.kinds_that(|kind| !kind.organises())
    }

    /// The kinds that hold others.
    pub fn organising_kinds(&self) -> Vec<String> {
        self.kinds_that(Kind::organises)
    }

    fn kinds_that(&self, wanted: impl Fn(&Kind) -> bool) -> Vec<String> {
        let kinds = self.kinds.iter().filter(|(_, kind)| wanted(kind));
        kinds.map(|(name, _)| name.clone()).collect()
    }

    /// The names of all fields, each once, in the order of the file.
    pub fn field_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for field in self.kinds.values().flat_map(|k| k.fields.keys()) {
            if !names.contains(&field.as_str()) {
                names.push(field);
            }
        }
        names
    }

    /// Whether an item of a kind can only be done with this field.
    pub fn asks_at_end(&self, kind: &str, field: &str) -> bool {
        self.gates_of(kind, &self.states.done)
            .filter(|gate| gate.state.is_some())
            .any(|gate| gate.needs.iter().any(|need| need.subject() == field))
    }

    /// The kinds that have a field, with what it is there.
    pub fn owners<'a>(&'a self, field: &'a str) -> impl Iterator<Item = (&'a str, &'a Field)> {
        self.kinds
            .iter()
            .filter_map(move |(name, kind)| Some((name.as_str(), kind.fields.get(field)?)))
    }

    /// What to say to one who gives a field that there is not, when it is known which one is meant.
    pub fn meant(&self, given: &str) -> Option<String> {
        let mut fields = self.kinds.iter().flat_map(|(kind, definition)| {
            let fields = definition.fields.iter();
            fields.map(move |(name, field)| (kind, name, field))
        });
        let (kind, name, field) =
            fields.find(|(_, _, field)| field.instead_of.iter().any(|other| other == given))?;
        Some(format!(
            "There is no '{given}'; {} has that in its '{name}' ({})",
            a(kind),
            field.help
        ))
    }

    /// Refuses fields a kind does not have, all of them at once, and names its own for the same thing.
    pub fn check_fields<'a>(
        &self,
        kind: &str,
        fields: impl Iterator<Item = &'a str>,
    ) -> Result<()> {
        let own = &self.kind(kind)?.fields;
        let foreign: Vec<&str> = fields.filter(|field| !own.contains_key(*field)).collect();
        let Some(first) = foreign.first() else {
            return Ok(());
        };
        let told = |(name, field): (&String, &Field)| format!("'{name}' ({})", field.help);
        let sentences: Vec<String> = foreign
            .iter()
            .map(|field| {
                let same = |own: &Field| {
                    self.owners(field)
                        .any(|(_, other)| other.about == own.about)
                };
                match own.iter().find(|(_, definition)| same(definition)) {
                    Some(counterpart) => {
                        format!(
                            "There is no '{field}' in {}; for that it has {}.",
                            a(kind),
                            told(counterpart)
                        )
                    }
                    None => {
                        let all: Vec<String> = own.iter().map(told).collect();
                        format!(
                            "There is no '{field}' in {}, nor one like it; it has {}.",
                            a(kind),
                            all.join(", ")
                        )
                    }
                }
            })
            .collect();
        Err(ToolError::invalid_value(first, sentences.join(" ")).into())
    }
}

/// The name of a kind as a sentence has it: "an epic", "a task".
pub fn a(kind: &str) -> String {
    let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {kind}")
}

/// A name that can be an argument of a tool and a column of the search table.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn not_a_name(name: &str) -> String {
    format!("'{name}' is no name: use small letters, digits and _, and begin with a letter")
}

/// What is wrong in the settings, and where: the keys that lead there and the word itself.
#[derive(Debug)]
struct Wrong {
    keys: Vec<String>,
    /// Which entry, when the last key has a list of them.
    entry: Option<usize>,
    word: String,
    why: String,
}

impl Wrong {
    fn new(keys: &[&str], word: &str, why: impl Into<String>) -> Self {
        Self {
            keys: keys.iter().map(|key| key.to_string()).collect(),
            entry: None,
            word: word.to_string(),
            why: why.into(),
        }
    }

    /// The reason with its line in the file. A section the file does not have is the built-in one, which does not go
    /// with what the file says elsewhere.
    fn at_its_line(self, text: &str) -> anyhow::Error {
        let keys = self.keys.join(".");
        match self.line(text) {
            Some(line) => anyhow!("line {line}, {keys}: {}", self.why),
            None => anyhow!("{keys}, built in and not in this file: {}", self.why),
        }
    }

    fn line(&self, text: &str) -> Option<usize> {
        let lines: Vec<&str> = text
            .lines()
            .map(|line| line.split(" #").next().unwrap_or_default())
            .collect();
        let find = |from: usize, wanted: &dyn Fn(&str) -> bool| {
            (from..lines.len()).find(|&number| wanted(lines[number]))
        };
        let section = format!("{}:", self.keys[0]);
        let mut at = find(0, &|line| line.starts_with(&section))?;
        for key in &self.keys[1..] {
            at = find(at, &|line| has_word(line, key, ":")).unwrap_or(at);
        }
        for _ in 0..self.entry.map_or(0, |number| number + 1) {
            at = find(at + 1, &|line| line.trim_start().starts_with("- ")).unwrap_or(at);
        }
        if !self.word.is_empty() {
            at = find(at, &|line| has_word(line, &self.word, "")).unwrap_or(at);
        }
        Some(at + 1)
    }
}

/// Whether a line has a word that stands alone and is followed by `then`.
fn has_word(line: &str, word: &str, then: &str) -> bool {
    let inside = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    line.match_indices(word).any(|(at, _)| {
        let after = &line[at + word.len()..];
        !line[..at].ends_with(inside) && !after.starts_with(inside) && after.starts_with(then)
    })
}
