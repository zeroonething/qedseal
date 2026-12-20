//! Spec drafting: write a skeleton an agent or human fills in. A draft is S1
//! until a human approves it, and its placeholder property fails on purpose so
//! an unfilled draft can never pass T2.

use super::discover::{parse_spec, spec_path_for};
use super::pydiscover;
use crate::core::errors::QedResult;
use crate::core::syntax::Lang;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub spec_file: String,
    pub function: String,
    pub created_file: bool,
    pub next: String,
}

fn placeholder(function: &str) -> String {
    format!(
        "  {function}: {{\n    // Describe what must always hold for {function}, then replace this property.\n    \"TODO: describe a property of {function}\": fc.property(fc.constant(null), () => {{\n      throw new Error(\"spec for {function} is not written yet\");\n    }}),\n  }},\n"
    )
}

fn module_specifier(source_file: &str) -> String {
    let base = Path::new(source_file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("index");
    format!("./{base}.js")
}

/// Add a draft entry for `function` (defined in `source_file`) to its spec file,
/// creating the file if needed. Existing entries are left alone.
pub fn draft(root: &Path, source_file: &str, function: &str) -> QedResult<Draft> {
    let spec_file = spec_path_for(source_file);
    let path = root.join(&spec_file);
    let next = format!(
        "fill in the properties in {spec_file}, then ask the human to run: qedseal spec approve {spec_file}"
    );
    // Class methods are keyed by their method name inside the spec.
    let key = function.rsplit('.').next().unwrap_or(function);
    let python = Lang::of(source_file) == Some(Lang::Python);
    if !path.exists() {
        let import_name = function.split('.').next().unwrap_or(function);
        let text = if python {
            pydiscover::new_spec_file(source_file, import_name, key)
        } else {
            format!(
                "import fc from \"fast-check\";\nimport {{ defineSpec }} from \"@qedseal/typescript\";\nimport {{ {import_name} }} from \"{}\";\n\nexport default defineSpec({{\n{}}});\n",
                module_specifier(source_file),
                placeholder(key)
            )
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, text)?;
        return Ok(Draft {
            spec_file,
            function: function.to_string(),
            created_file: true,
            next,
        });
    }
    let text = std::fs::read_to_string(&path)?;
    let parsed = parse_spec(&spec_file, &text)?;
    if parsed.functions.contains_key(key) {
        return Ok(Draft {
            spec_file,
            function: function.to_string(),
            created_file: false,
            next: format!("{key} already has a spec entry in the file"),
        });
    }
    if python {
        // A new property goes at the end; keep the source name importable.
        let mut out = text.trim_end().to_string();
        out.push('\n');
        out.push_str(&pydiscover::placeholder(key));
        std::fs::write(&path, out)?;
        return Ok(Draft {
            spec_file,
            function: function.to_string(),
            created_file: false,
            next,
        });
    }
    let insert_at = super::discover::functions_object_open(&spec_file, &text)?;
    let mut out = String::with_capacity(text.len() + 256);
    out.push_str(&text[..insert_at]);
    out.push('\n');
    out.push_str(&placeholder(key));
    out.push_str(text[insert_at..].trim_start_matches('\n'));
    std::fs::write(&path, out)?;
    Ok(Draft {
        spec_file,
        function: function.to_string(),
        created_file: false,
        next,
    })
}
