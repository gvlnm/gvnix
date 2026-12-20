use crate::Value;
use std::ffi::OsString;
use std::path::PathBuf;

/// The class of an action; what the policy reasons about (02 §9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ActionClass {
    Read,
    Write,
    Delete,
    Exec,
    Net,
    Admin,
}

/// What an action touches.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Path(PathBuf),
    Pid(u32),
    Host(String),
    Clock,
    User(String),
    Secret(String),
    /// One resolved address of a network connection (`net.connect`, api-0.118,
    /// docs/13-curl.md §3).
    Net(crate::NetTarget),
    None,
}

/// A static manifest entry: every action an applet can ever emit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ActionDef {
    pub name: &'static str,
    pub class: ActionClass,
    pub doc: &'static str,
}

/// An action this invocation will perform.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub name: &'static str,
    /// Filled from the manifest by the dispatcher when left `None`.
    pub class: Option<ActionClass>,
    pub resources: Vec<Resource>,
    pub attrs: Vec<(&'static str, Value)>,
}

impl Action {
    pub fn new(name: &'static str) -> Action {
        Action {
            name,
            class: None,
            resources: Vec::new(),
            attrs: Vec::new(),
        }
    }

    pub fn resource(mut self, r: Resource) -> Action {
        self.resources.push(r);
        self
    }

    /// Adds `Resource::Path` for each operand; `-` (stdin) is skipped.
    pub fn paths(mut self, ps: &[OsString]) -> Action {
        for p in ps {
            if p != "-" {
                self.resources.push(Resource::Path(PathBuf::from(p)));
            }
        }
        self
    }

    /// [`paths`](Self::paths) for tools that open every operand as a file (util-linux,
    /// `StageIo::open_files`): `-` is a path resource too.
    pub fn files(mut self, ps: &[OsString]) -> Action {
        for p in ps {
            self.resources.push(Resource::Path(PathBuf::from(p)));
        }
        self
    }

    pub fn attr(mut self, k: &'static str, v: impl Into<Value>) -> Action {
        self.attrs.push((k, v.into()));
        self
    }

    pub fn class(mut self, c: ActionClass) -> Action {
        self.class = Some(c);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_skip_stdin() {
        let a = Action::new("cat.read").paths(&["-".into(), "a".into()]);
        assert_eq!(a.resources, vec![Resource::Path("a".into())]);
    }

    #[test]
    fn files_keep_the_dash() {
        let a = Action::new("rev.read").files(&["-".into(), "a".into()]);
        assert_eq!(
            a.resources,
            vec![Resource::Path("-".into()), Resource::Path("a".into())]
        );
    }

    #[test]
    fn resource_serializes_snake_case() {
        let j = serde_json::to_string(&Resource::Path("a".into())).unwrap();
        assert_eq!(j, r#"{"path":"a"}"#);
    }
}
