fn builtin_completion_item(
    block: &rake::BuiltinBlockDescription,
    label: &str,
    insert_name: &str,
) -> Value {
    let parameters = block
        .signature
        .split_once('(')
        .and_then(|(_, tail)| tail.strip_suffix(')'))
        .unwrap_or("");
    let arguments = parameters
        .split(", ")
        .enumerate()
        .filter_map(|(index, parameter)| {
            (!parameter.is_empty()).then(|| {
                format!(
                    "${{{}:{}}}",
                    index + 1,
                    parameter
                        .split_once(':')
                        .map(|(name, _)| name)
                        .unwrap_or(parameter)
                )
            })
        })
        .collect::<Vec<_>>()
        .join(", ");
    let extension_note = block.extension.map(|extension| {
        format!(
            " Scratch extension `{extension}`; available in {}.",
            block.runtimes.join(" and ")
        )
    }).unwrap_or_default();
    json!({
        "label": label,
        "kind": 3,
        "detail": format!("{}.{} — {}{}", block.namespace, block.signature, block.description, extension_note),
        "insertText": format!("{}({arguments})", insert_name),
        "insertTextFormat": 2,
        "sortText": format!("0-{label}")
    })
}

fn text_function_completion_items(prefix: &str) -> Vec<Value> {
    text_function_descriptions()
        .into_iter()
        .filter(|function| function.name.starts_with(prefix))
        .map(|function| {
            let parameters = function
                .signature
                .split_once('(')
                .and_then(|(_, tail)| tail.split_once(')').map(|(parameters, _)| parameters))
                .unwrap_or("");
            let arguments = parameters
                .split(", ")
                .enumerate()
                .map(|(index, parameter)| {
                    let name = parameter.split_once(':').map(|(name, _)| name).unwrap_or(parameter);
                    format!("${{{}:{name}}}", index + 1)
                })
                .collect::<Vec<_>>()
                .join(", ");
            json!({
                "label": function.name,
                "kind": 3,
                "detail": format!("Text.{} — {}", function.signature, function.description),
                "insertText": format!("{}({arguments})", function.name),
                "insertTextFormat": 2,
                "sortText": format!("0-{}", function.name)
            })
        })
        .collect()
}

fn array_method_completion_items(prefix: &str) -> Vec<Value> {
    array_method_descriptions()
        .into_iter()
        .filter(|method| method.name.starts_with(prefix))
        .map(|method| {
            let parameters = method
                .signature
                .split_once('(')
                .and_then(|(_, tail)| tail.split_once(')').map(|(parameters, _)| parameters))
                .unwrap_or("");
            let arguments = parameters
                .split(", ")
                .filter(|parameter| !parameter.is_empty())
                .enumerate()
                .map(|(index, parameter)| {
                    let name = parameter.split_once(':').map(|(name, _)| name).unwrap_or(parameter);
                    format!("${{{}:{name}}}", index + 1)
                })
                .collect::<Vec<_>>()
                .join(", ");
            json!({
                "label": method.name,
                "kind": 2,
                "detail": format!("{} — {}", method.signature, method.description),
                "insertText": format!("{}({arguments})", method.name),
                "insertTextFormat": 2,
                "sortText": format!("0-{}", method.name)
            })
        })
        .collect()
}

fn scratch_list_method_completion_items(
    descriptions: &[rake::BuiltinBlockDescription],
    prefix: &str,
) -> Vec<Value> {
    let mut items = vec![];
    for block in descriptions.iter().filter(|block| {
        block.namespace == "Scratch.Generics.List" && block.member.starts_with(prefix)
    }) {
        let parameters = block
            .signature
            .split_once('(')
            .and_then(|(_, tail)| tail.split_once(')').map(|(parameters, _)| parameters))
            .unwrap_or("");
        let arguments = parameters
            .split(", ")
            .skip(1)
            .enumerate()
            .map(|(index, parameter)| {
                let name = parameter
                    .split_once(':')
                    .map(|(name, _)| name)
                    .unwrap_or(parameter);
                format!("${{{}:{name}}}", index + 1)
            })
            .collect::<Vec<_>>()
            .join(", ");
        items.push(json!({
            "label": block.member,
            "kind": 3,
            "detail": format!("{} — {}", block.signature, block.description),
            "insertText": format!("{}({arguments})", block.member),
            "insertTextFormat": 2,
            "sortText": format!("0-{}", block.member)
        }));
    }
    items
}

fn scratch_namespace_completions(
    descriptions: &[rake::BuiltinBlockDescription],
    namespace: &str,
    prefix: &str,
) -> Vec<Value> {
    let mut child_namespaces = BTreeSet::new();
    let mut items = Vec::new();
    let child_prefix = format!("{namespace}.");

    for block in descriptions {
        if block.namespace == namespace {
            if block.member.starts_with(prefix) {
                items.push(builtin_completion_item(block, block.member, block.member));
            }
        } else if let Some(suffix) = block.namespace.strip_prefix(&child_prefix) {
            let child = suffix.split('.').next().unwrap_or_default();
            if child.starts_with(prefix) {
                child_namespaces.insert(child.to_string());
            }
        }
    }

    for child in child_namespaces {
        items.push(json!({
            "label": child,
            "kind": 9,
            "detail": "Scratch namespace",
            "insertText": child,
            "sortText": format!("0-{child}")
        }));
    }
    if namespace == "Scratch.Generics.List" && "new".starts_with(prefix) {
        items.push(json!({
            "label": "new",
            "kind": 3,
            "detail": "Create a named Scratch list in a module-scope variable declaration",
            "insertText": "new()",
            "sortText": "0-new"
        }));
    }
    items
}

/// Completions inside a string literal: the special names of a target argument, such
/// as `_mouse_` in `Scratch.Motion.goTo("`. `None` when the cursor is not in a string.
fn string_completion_items(document: &Document, position: Position) -> Option<Vec<Value>> {
    let before = document.text_until(position);
    let quote = before.rfind('"')?;
    let typed = &before[quote + 1..];
    if typed.contains('\n') {
        return None;
    }
    // The text before an opening quote is complete; before a closing one it is not.
    let tokens = source_tokens(&before[..quote]).ok()?;
    let Some((name, argument)) = builtin_argument_at_end(&tokens) else {
        return Some(Vec::new());
    };
    // Replace the rest of an already closed name, but nothing after an open quote.
    let after = document
        .text
        .split('\n')
        .nth(position.line as usize)
        .and_then(|line| line.strip_prefix(before.rsplit('\n').next().unwrap_or("")))
        .unwrap_or("");
    let rest = after
        .find(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .filter(|end| after[*end..].starts_with('"'))
        .unwrap_or(0) as u32;
    let start_character = position.character - typed.encode_utf16().count() as u32;
    Some(
        rake::special_target_descriptions(&name, argument)
            .iter()
            .enumerate()
            .filter(|(_, target)| target.name.starts_with(typed))
            .map(|(index, target)| {
                json!({
                    "label": target.name,
                    "kind": 21,
                    "detail": target.description,
                    "sortText": format!("0-{index}"),
                    "filterText": target.name,
                    "textEdit": {
                        "range": {
                            "start": {"line": position.line, "character": start_character},
                            "end": {"line": position.line, "character": position.character + rest}
                        },
                        "newText": target.name
                    }
                })
            })
            .collect(),
    )
}
