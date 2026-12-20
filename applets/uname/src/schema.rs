use crate::args::UnameOptions;
use gvnix_applet_api::prelude::*;

// Spec card §4: the fields, in this order (append-only within major version 1). The ids
// `define_schema!` generates (`UNAME::KERNEL_NAME`, …) are the field numbers, so the schema
// and `ORDER` below can never disagree.
define_schema! {
    pub UNAME = "coreutils.uname" @ 1 {
        kernel_name       : Str [Free] "kernel name, as uname(2) sysname (e.g. Linux)",
        nodename          : Str [Free] "hostname of this node, as uname(2) nodename",
        kernel_release    : Str [Free] "kernel release, as uname(2) release (e.g. 6.8.0-147-generic)",
        kernel_version    : Str [Free] "kernel build version, as uname(2) version (e.g. #147-Ubuntu SMP …)",
        machine           : Str [Free] "hardware name, as uname(2) machine (e.g. x86_64)",
        processor         : Str [Free] "processor type; unknown on platforms that do not report one",
        hardware_platform : Str [Free] "hardware platform; unknown on platforms that do not report one",
        operating_system  : Str [Free] "operating system name, e.g. GNU/Linux",
    }
}

/// One field of the schema, plus the option that turns it on.
pub struct Field {
    /// The schema field name (spec card §4).
    pub name: &'static str,
    /// Its id in `UNAME`.
    pub id: FieldId,
    /// The option of spec card §2 that activates it.
    pub opt: fn(&UnameOptions) -> bool,
}

/// The eight fields **in GNU's fixed print order** (spec card §7 pitfall 1): `uname -mrs`
/// prints sysname, release, machine — never in the order the flags were given. It is also
/// the field order of the schema, so `ORDER[i].id == i`.
pub const ORDER: &[Field] = &[
    Field {
        name: "kernel_name",
        id: UNAME::KERNEL_NAME,
        opt: |o| o.kernel_name,
    },
    Field {
        name: "nodename",
        id: UNAME::NODENAME,
        opt: |o| o.nodename,
    },
    Field {
        name: "kernel_release",
        id: UNAME::KERNEL_RELEASE,
        opt: |o| o.kernel_release,
    },
    Field {
        name: "kernel_version",
        id: UNAME::KERNEL_VERSION,
        opt: |o| o.kernel_version,
    },
    Field {
        name: "machine",
        id: UNAME::MACHINE,
        opt: |o| o.machine,
    },
    Field {
        name: "processor",
        id: UNAME::PROCESSOR,
        opt: |o| o.processor,
    },
    Field {
        name: "hardware_platform",
        id: UNAME::HARDWARE_PLATFORM,
        opt: |o| o.hardware_platform,
    },
    Field {
        name: "operating_system",
        id: UNAME::OPERATING_SYSTEM,
        opt: |o| o.operating_system,
    },
];

/// The fields this invocation prints, in `ORDER` order (spec card §4.1).
pub fn selected(o: &UnameOptions) -> Vec<&'static Field> {
    ORDER.iter().filter(|f| o.wants(f)).collect()
}

/// The fields the output schema announces as present, in `ORDER` order. `run()` fills
/// exactly these: with projection pushdown (spec card §4.3) that is the flags' fields plus
/// the ones a query named, and the row builder rejects any other.
pub fn present_of(s: &Schema) -> Vec<&'static Field> {
    ORDER.iter().filter(|f| s.is_present(f.id)).collect()
}

/// The schema with exactly `fields` present (spec card §4.1). Pure: no I/O.
pub fn with_present(fields: &[&Field]) -> Result<Arc<Schema>, PlanError> {
    let names: Vec<&str> = fields.iter().map(|f| f.name).collect();
    Ok(Arc::new(
        UNAME::schema()
            .with_present(&names)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types and costs.
    #[test]
    fn schema_fields_are_the_eight_of_the_spec_card_in_order() {
        let s = UNAME::schema();
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(
            names,
            [
                "kernel_name",
                "nodename",
                "kernel_release",
                "kernel_version",
                "machine",
                "processor",
                "hardware_platform",
                "operating_system"
            ]
        );
        assert_eq!(s.id.to_string(), "coreutils.uname@1");
        for f in &s.fields {
            assert_eq!(f.ty, LogicalType::Str, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        // `ORDER` is the schema order, and the generated ids agree with it.
        for (i, f) in ORDER.iter().enumerate() {
            assert_eq!(f.id as usize, i, "{}", f.name);
            assert_eq!(UNAME.field_id(f.name), Some(f.id));
        }
    }

    #[test]
    fn present_mask_lists_only_the_given_fields() {
        let o = UnameOptions {
            nodename: true,
            machine: true,
            ..Default::default()
        };
        let s = with_present(&selected(&o)).expect("schema");
        assert_eq!(s.present_names(), vec!["nodename", "machine"]);
        // the mask is in schema order, not in the order the flags were asked for
        let o = UnameOptions {
            machine: true,
            nodename: true,
            ..Default::default()
        };
        assert_eq!(
            with_present(&selected(&o)).expect("s").present_names(),
            vec!["nodename", "machine"]
        );
    }
}
