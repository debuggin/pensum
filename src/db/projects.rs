//! Projects: the top of everything. An item is in exactly one.

use super::memories::{Of, named_by};
use super::{Change, Database, rows, run};
use crate::error::{ErrorCode, ToolError};
use crate::types::{Author, Project};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

const MAX_PREFIX: usize = 8;

/// A project as it is shown.
#[derive(Debug, Clone)]
pub struct ProjectView {
    pub name: String,
    pub prefix: String,
    /// They hold for everything in it.
    pub memories: Vec<String>,
    /// How many of its items are not finished.
    pub unfinished: i64,
}

fn parse(row: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        number: row.get("number")?,
        name: row.get("name")?,
        prefix: row.get("prefix")?,
    })
}

pub(super) fn find(conn: &Connection, name: &str) -> Result<Option<Project>> {
    Ok(conn
        .prepare_cached("SELECT * FROM projects WHERE name = ?1")?
        .query_row([name], parse)
        .optional()?)
}

pub(super) fn by_number(conn: &Connection, number: i64) -> Result<Project> {
    Ok(conn
        .prepare_cached("SELECT * FROM projects WHERE number = ?1")?
        .query_row([number], parse)?)
}

fn check_name(change: &Change, name: &str) -> Result<()> {
    let why = if name.trim().is_empty() || name.trim() != name || name.contains('\n') {
        "a project needs a name of one line, without spaces around it".to_string()
    } else if find(change.conn, name)?.is_some() {
        format!("there is a project '{name}' already")
    } else {
        return Ok(());
    };
    Err(ToolError::invalid_value("name", why).into())
}

impl Database {
    pub fn create_project(
        &self,
        author: &Author,
        name: &str,
        prefix: &str,
        memories: &[String],
    ) -> Result<ProjectView> {
        self.change(author, None, |change| {
            check_name(change, name)?;
            let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            if prefix.is_empty() || prefix.len() > MAX_PREFIX || !prefix.chars().all(fits) {
                return Err(ToolError::invalid_value(
                    "prefix",
                    format!("the prefix has 1 to {MAX_PREFIX} small letters and digits"),
                )
                .into());
            }
            let used: Option<String> = change
                .conn
                .prepare_cached("SELECT name FROM projects WHERE prefix = ?1")?
                .query_row([prefix], |row| row.get(0))
                .optional()?;
            if let Some(other) = used {
                return Err(ToolError::invalid_value(
                    "prefix",
                    format!("the ids of the project '{other}' begin with '{prefix}' already"),
                )
                .into());
            }
            run(
                change.conn,
                "INSERT INTO projects (name, prefix) VALUES (?1, ?2)",
                [name, prefix],
            )?;
            let number = change.conn.last_insert_rowid();
            change.record_project(number, "created", None, Some(prefix))?;
            change.set_memories(Of::Project(number), memories)?;
            self.project_view(by_number(change.conn, number)?)
        })
    }

    /// Changes the name of a project, and adds and takes away memories. Its prefix stays, because the ids of its items have it.
    pub fn update_project(
        &self,
        author: &Author,
        project: &str,
        name: Option<&str>,
        add: &[String],
        remove: &[String],
        reason: Option<&str>,
    ) -> Result<ProjectView> {
        self.change(author, reason, |change| {
            let project = self.project(project)?;
            if let Some(name) = name.filter(|name| *name != project.name) {
                check_name(change, name)?;
                run(
                    change.conn,
                    "UPDATE projects SET name = ?2 WHERE number = ?1",
                    params![project.number, name],
                )?;
                change.record_project(project.number, "name", Some(&project.name), Some(name))?;
            }
            let mut memories = named_by(change.conn, Of::Project(project.number))?;
            if let Some(unknown) = remove.iter().find(|memory| !memories.contains(memory)) {
                return Err(ToolError::invalid_value(
                    "remove",
                    format!("'{unknown}' is none of the memories of {}", project.name),
                )
                .into());
            }
            memories.retain(|memory| !remove.contains(memory));
            for memory in add {
                if !memories.contains(memory) {
                    memories.push(memory.clone());
                }
            }
            change.set_memories(Of::Project(project.number), &memories)?;
            self.check_heirs(Of::Project(project.number))?;
            self.project_view(by_number(change.conn, project.number)?)
        })
    }

    pub fn project(&self, name: &str) -> Result<Project> {
        find(&self.conn, name)?.ok_or_else(|| {
            let message = match self.project_names() {
                Ok(names) => format!(
                    "There is no project '{name}'. There are: {}",
                    names.join(", ")
                ),
                Err(e) => return e,
            };
            ToolError::new(ErrorCode::NotFound, message).into()
        })
    }

    fn project_names(&self) -> Result<Vec<String>> {
        rows(
            &self.conn,
            "SELECT name FROM projects ORDER BY name",
            [],
            |row| row.get(0),
        )
    }

    /// The project that is meant: the one a call names, else the one the caller's settings name, else the only one there
    /// is. With several it is never guessed.
    pub fn meant(&self, named: Option<String>, own: Option<&str>) -> Result<String> {
        if let Some(name) = named.as_deref().or(own) {
            return Ok(self.project(name)?.name);
        }
        let mut names = self.project_names()?;
        match names.len() {
            1 => Ok(names.remove(0)),
            0 => Err(ToolError::new(
                ErrorCode::NotFound,
                "There is no project yet. add(kind=\"project\", title=\"...\", prefix=\"...\") makes one",
            )
            .into()),
            _ => Err(ToolError::invalid_value(
                "project",
                format!("say which: {}. The settings of your client can name it once, in the header Project", names.join(" or ")),
            )
            .into()),
        }
    }

    pub fn projects(&self) -> Result<Vec<ProjectView>> {
        rows(
            &self.conn,
            "SELECT * FROM projects ORDER BY name",
            [],
            parse,
        )?
        .into_iter()
        .map(|project| self.project_view(project))
        .collect()
    }

    fn project_view(&self, project: Project) -> Result<ProjectView> {
        Ok(ProjectView {
            memories: named_by(&self.conn, Of::Project(project.number))?,
            unfinished: self
                .conn
                .prepare_cached(
                    "SELECT COUNT(*) FROM items
                     WHERE project = ?1 AND state IN (SELECT value FROM json_each(?2))",
                )?
                .query_row(params![project.number, self.unfinished_states()], |row| {
                    row.get(0)
                })?,
            name: project.name,
            prefix: project.prefix,
        })
    }

    pub fn project_of(&self, number: i64) -> Result<Project> {
        by_number(&self.conn, number)
    }
}
