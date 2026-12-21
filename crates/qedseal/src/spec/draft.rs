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
    /// The Dafny model placeholder written for `--t5`, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_file: Option<String>,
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
    if let Some(lang) = Lang::of(source_file).filter(|l| l.is_native()) {
        let created = !path.exists();
        let text = if created {
            super::native_draft::new_file(lang, root, source_file, &spec_file, key)
        } else {
            let text = std::fs::read_to_string(&path)?;
            if parse_spec(&spec_file, &text)?.functions.contains_key(key) {
                return Ok(Draft {
                    spec_file,
                    function: function.to_string(),
                    created_file: false,
                    next: format!("{key} already has a spec entry in the file"),
                    model_file: None,
                });
            }
            super::native_draft::add_to(lang, &text, key)
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, text)?;
        return Ok(Draft {
            spec_file,
            function: function.to_string(),
            created_file: created,
            next,
            model_file: None,
        });
    }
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
            model_file: None,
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
            model_file: None,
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
            model_file: None,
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
        model_file: None,
    })
}

/// A Dafny model placeholder for T5 that fails verification on purpose.
fn model_placeholder(source_file: &str, key: &str) -> String {
    format!(
        "// QEDseal T5 model of `{key}` in {source_file}. Replace this placeholder with a\n// top-level function `{key}` with the same parameters (int, nat, bool or seq of\n// them), whose `requires` and `ensures` state the contract and whose body Dafny\n// can prove. Never use assume, {{:axiom}}, {{:verify false}} or {{:extern}}.\n\nfunction {key}(): int\n  ensures false // fails on purpose until the model is written\n{{\n  0\n}}\n"
    )
}

/// Draft the spec entry, then a Dafny model for T5 if the source has none.
/// The spec's T5 opt-in is left to the author: it needs an arguments generator.
pub fn draft_with_model(root: &Path, source_file: &str, function: &str) -> QedResult<Draft> {
    let mut d = draft(root, source_file, function)?;
    let key = function.rsplit('.').next().unwrap_or(function);
    let model = crate::ladder::dafny::model_path_for(source_file);
    let path = root.join(&model);
    if !path.exists() {
        std::fs::write(&path, model_placeholder(source_file, key))?;
    }
    let opt_in = if let Some(lang) = Lang::of(source_file).filter(|l| l.is_native()) {
        super::native_draft::t5_hint(lang, key)
    } else if Lang::of(source_file) == Some(Lang::Python) {
        format!("define_spec(t5={{\"{key}\": st.tuples(...)}})")
    } else {
        format!("{{ t5: {{ {key}: fc.tuple(...) }} }} as defineSpec's options")
    };
    d.next = format!(
        "{}; write the model in {model} and opt {key} in with {opt_in}, then ask the human to run: qedseal spec approve {model}",
        d.next
    );
    d.model_file = Some(model);
    Ok(d)
}
