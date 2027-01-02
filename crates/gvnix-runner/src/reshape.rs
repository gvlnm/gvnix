//! `select:` of a port (02 §7.1, F47): each input's records get the names and values that all
//! of them share, before the inputs are put together.
//!
//! The list is that of `SELECT`, row by row. It differs in two points. `*` is every other
//! field: one that the list makes itself is not there twice. And a field that an input does not
//! have is NULL, also when it is written in double quotes, as the inputs of a port differ.

use gvnix_core::{LogicalType, Value};
use gvnix_plan::StageQuery;
use gvnix_sql::ast::{Expr, SelectItem};
use gvnix_sql::{BExpr, Scope, Ty, bind};

/// A field and its type, `None` while nothing is known of it.
pub type Field = (String, Option<LogicalType>);

/// A list as it was written.
#[derive(Debug, PartialEq)]
pub struct Reshape {
    pub text: String,
    items: Vec<(String, Expr)>,
    star: bool,
}

/// The list for one input.
#[derive(Debug)]
pub struct Made {
    /// What comes out.
    pub fields: Vec<Field>,
    /// The fields of the input it reads.
    pub reads: Vec<String>,
    exprs: Vec<BExpr>,
    env: gvnix_sql::Env,
}

/// Parses a list. The message does not name the port.
pub fn parse(text: &str) -> Result<Reshape, String> {
    let bad = |m: &str| Err(format!("select '{text}': {m}"));
    let q = StageQuery::parse(&[format!("SELECT {text}")], &[])
        .map_err(|e| format!("select '{text}': {}", e.err.message))?;
    let registry = gvnix_sql::FunctionRegistry::builtin();
    let [(_, one)] = &q.parts[..] else {
        return bad("one list of fields");
    };
    if one.filter.is_some()
        || one.distinct
        || one.limit.is_some()
        || one.offset > 0
        || q.whole_input(registry).is_some()
    {
        return bad("a list of fields and expressions for each record, nothing else");
    }
    let (mut items, mut star) = (Vec::<(String, Expr)>::new(), false);
    for i in one.select.iter().flatten() {
        match i {
            SelectItem::Wildcard => star = true,
            SelectItem::Expr { expr, .. } => {
                let name = i.name().unwrap_or_default();
                if items.iter().any(|(n, _)| *n == name) {
                    return bad(&format!("two fields named '{name}'"));
                }
                items.push((name, expr.clone()));
            }
        }
    }
    let r = Reshape {
        text: text.to_string(),
        items,
        star,
    };
    // mistakes that no input can put right: unknown functions, wrong numbers of arguments
    r.for_input(&[], false, None, gvnix_sql::Env::default())
        .map_err(|m| format!("select '{text}': {m}"))?;
    Ok(r)
}

impl Reshape {
    /// The fields its expressions name.
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.items.iter().flat_map(|(_, e)| e.fields()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn star(&self) -> bool {
        self.star
    }

    /// Whether `*` hands on a later field of this name.
    pub fn hands_on(&self, name: &str) -> bool {
        self.star && !self.items.iter().any(|(n, _)| n == name)
    }

    /// Fits the list to an input with the fields `own`. `source`: its rows have one more value
    /// at the end, the name of the input; `*` does not hand it on. `want`: what the query reads
    /// of the result, if it names it.
    pub fn for_input(
        &self,
        own: &[Field],
        source: bool,
        want: Option<&[String]>,
        env: gvnix_sql::Env,
    ) -> Result<Made, String> {
        let wanted = |n: &str| want.is_none_or(|w| w.iter().any(|x| x == n));
        let mut all = own.to_vec();
        if source {
            all.push((crate::decode::SOURCE.into(), Some(LogicalType::StrOrBytes)));
        }
        let has = |n: &str| all.iter().any(|(m, _)| m == n);
        let schema = crate::decode::plain_schema(&all);
        let scope = Scope::new(&schema);
        let mut m = Made {
            fields: Vec::new(),
            reads: Vec::new(),
            exprs: Vec::new(),
            env,
        };
        for (name, e) in self.items.iter().filter(|(n, _)| wanted(n)) {
            for f in e.fields() {
                if !m.reads.contains(&f) {
                    m.reads.push(f);
                }
            }
            let mut e = e.clone();
            e.map_fields(&mut |f| {
                if let Expr::Field { path, pos, .. } = f
                    && !has(path)
                {
                    *f = Expr::Lit(Value::Null, *pos);
                }
            });
            let b = bind(&e, &scope).map_err(|e| format!("field '{name}': {}", e.message))?;
            let ty = match (&b.expr, b.ty) {
                (BExpr::Field(i), _) => all[*i as usize].1,
                (_, Ty::Null) => None,
                (_, t) => Some(t.logical()),
            };
            m.fields.push((name.clone(), ty));
            m.exprs.push(b.expr);
        }
        for (i, (n, t)) in own.iter().enumerate() {
            if self.hands_on(n) && wanted(n) {
                m.fields.push((n.clone(), *t));
                m.exprs.push(BExpr::Field(i as u32));
                if !m.reads.contains(n) {
                    m.reads.push(n.clone());
                }
            }
        }
        Ok(m)
    }
}

impl Made {
    /// A row of the input as a row of [`Self::fields`].
    pub fn row(&self, own: &[Value]) -> Vec<Value> {
        self.exprs.iter().map(|e| e.eval(own, &self.env)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> Vec<Field> {
        let f = |n: &str, t| (n.to_string(), Some(t));
        vec![
            f("@timestamp", LogicalType::StrOrBytes),
            f("level", LogicalType::StrOrBytes),
            f("code", LogicalType::U64),
        ]
    }

    fn made(text: &str, want: Option<&[&str]>) -> (Vec<String>, Vec<Value>, Vec<String>) {
        let want: Option<Vec<String>> = want.map(|w| w.iter().map(ToString::to_string).collect());
        let m = parse(text)
            .unwrap()
            .for_input(&own(), true, want.as_deref(), gvnix_sql::Env::default())
            .unwrap();
        let row = [
            Value::from("t1"),
            Value::from("WARN"),
            Value::U64(7),
            Value::from("in.gz"),
        ];
        let names = m.fields.iter().map(|(n, _)| n.clone()).collect();
        (names, m.row(&row), m.reads)
    }

    #[test]
    fn names_values_and_the_star() {
        let (n, v, _) = made("\"@timestamp\" AS time, LOWER(level) AS level, *", None);
        assert_eq!(n, ["time", "level", "@timestamp", "code"]);
        assert_eq!(
            v,
            [
                Value::from("t1"),
                Value::from("warn"),
                Value::from("t1"),
                Value::U64(7)
            ]
        );
        // only what is asked for
        let (n, _, reads) = made(
            "\"@timestamp\" AS time, LOWER(level) AS level, *",
            Some(&["level"]),
        );
        assert_eq!(
            (n, reads),
            (vec!["level".to_string()], vec!["level".to_string()])
        );
    }

    #[test]
    fn what_an_input_does_not_have_is_null() {
        let (_, v, _) = made(
            "COALESCE(status, code) AS s, \"no such\" AS n, LOWER(x) AS l, source AS f",
            None,
        );
        assert_eq!(
            v,
            [
                Value::U64(7),
                Value::Null,
                Value::Null,
                Value::from("in.gz")
            ]
        );
    }

    #[test]
    fn mistakes() {
        for (t, want) in [
            ("a AS x, b AS x", "two fields named 'x'"),
            ("count(*) AS n", "for each record"),
            ("a WHERE b = 1", "for each record"),
            ("a LIMIT 1", "for each record"),
            ("nofunc(a) AS n", "nofunc"),
            ("a,,b", "select 'a,,b'"),
        ] {
            let e = parse(t).unwrap_err();
            assert!(e.contains(want), "{t}: {e}");
        }
    }
}
