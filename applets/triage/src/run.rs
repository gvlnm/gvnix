use gvnix_applet_api::prelude::*;

/// `triage`: the input, row for row, unchanged (spec card §1).
///
/// The routing is the core's (04 §8, 02 §6): the runner applies the reserved
/// `--out_<P>=COND`, `--err_<P>=COND`, `--port` and `--routes` options to what this stage
/// emits, so `run` only moves rows from the input to the output — the front end of the
/// `Route` plan node, `cat` for rows. A byte stream arrives as `gvnix.text@1` rows
/// `{line, lineno}` and leaves as them; the values are emitted as they came
/// (`emit_values`), never parsed, filtered or reordered here.
pub fn run(
    a: &crate::args::TriageArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // The pilot's only mode is `First` (card §2); the F8 values are refused by `parse`.
    let _ = a.mode;
    // This stage's output schema: what `plan::describe` returned (the upstream's, or
    // `gvnix.text@1`). A row that arrives with another schema is a side row (api-0.24: a
    // producer's structure-for-its-formatter, `ls`'s directory groups) — structure, not
    // data — and it travels on as one, under its own schema.
    let ours = io.out().schema().clone();
    // Operands when given (`triage f g`, lazily authorized, `-` = the stage input); with
    // none, the one operand is the stage input.
    for op in io.open_operands(ctx, &a.operands) {
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                // GNU's tools report the failed open and go on with the next file.
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        // the operand's name for a read error, copied: `rows` borrows `op.input` mutably
        let path = op.path().to_path_buf();
        let mut rows = op.input.rows();
        while let Some(row) = rows.next_row() {
            let row = match row {
                Ok(r) => r,
                Err(e) => {
                    // a read error is reported with the operand's name, and the next
                    // operand goes on (as `cat`, `cut`)
                    let _ = io.soft_error(&path, &e);
                    break;
                }
            };
            // the schema decided before `take_current` (api-0.75: the row's values are
            // taken out of the input, so the borrow ends here)
            let schema = row.schema().clone();
            let vals = rows.take_current();
            let flow = if schema.id == ours.id {
                io.out().emit_values(vals)
            } else {
                io.out().side_row(&schema, vals)
            };
            // After every emit: a closed consumer ends the run (04 §4).
            if flow == Flow::Stop {
                return Ok(io.status());
            }
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::__private::{FieldDef, SchemaId};
    use gvnix_applet_api::prelude::*;
    use gvnix_applet_api::testing;

    #[test]
    fn rows_pass_through_unchanged() {
        // a byte stream arrives as gvnix.text@1 rows and leaves as them: the text rendering
        // of a text row is its line, so the output is the input's lines
        let out = testing::run::<crate::Triage>(&[], b"a\nb\nc\n");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"a\nb\nc\n");
        let out = testing::run::<crate::Triage>(&[], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"");
    }

    #[test]
    fn rows_edge_passes_the_values_through() {
        // the in-process rows edge (api-0.75's take_current): the values leave as they
        // came, under the schema they came with
        let schema = Arc::new(Schema::new(
            SchemaId::new("test.in", "1"),
            vec![
                FieldDef::new("a", LogicalType::U64, FieldCost::Free, "a"),
                FieldDef::new("b", LogicalType::Str, FieldCost::Free, "b"),
            ],
        ));
        let batch = testing::Batch::new(
            schema.clone(),
            vec![
                vec![Value::U64(1), Value::from("x")],
                vec![Value::U64(2), Value::from("y")],
            ],
        );
        let out =
            testing::run_rows::<crate::Triage>(&[], testing::Feed::Rows(vec![batch]), &[], None);
        assert_eq!(
            out.run.code,
            0,
            "{}",
            String::from_utf8_lossy(&out.run.stderr)
        );
        assert_eq!(out.rows.len(), 2, "{out:?}");
        for (i, (s, row)) in out.rows.iter().enumerate() {
            assert_eq!(s.id, schema.id);
            assert_eq!(row[0], Value::U64(i as u64 + 1));
            assert_eq!(row[1], Value::from(["x", "y"][i]));
        }
    }

    #[test]
    fn a_missing_operand_is_a_soft_error() {
        let out = testing::run::<crate::Triage>(&["nope"], b"");
        assert_eq!(out.code, 1);
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("No such file or directory"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// File operands, read in order and removed after the test whatever the verdict
    /// (08 §4 step 9.8).
    struct Scratch(Vec<&'static str>);
    impl Drop for Scratch {
        fn drop(&mut self) {
            for f in self.0.iter() {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    #[test]
    fn file_operands_are_read_in_order() {
        let _guard = Scratch(vec!["job163-run-a", "job163-run-b"]);
        std::fs::write("job163-run-a", "1\n2\n").unwrap();
        std::fs::write("job163-run-b", "3\n").unwrap();
        let out = testing::run::<crate::Triage>(&["job163-run-a", "job163-run-b"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"1\n2\n3\n");
    }
}
