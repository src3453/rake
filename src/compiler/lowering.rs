struct GeneratedSymbolAllocator {
    next_id: usize,
    next_result: usize,
    used_names: Vec<String>,
}

impl GeneratedSymbolAllocator {
    fn new(symbols: &[Symbol]) -> Self {
        Self {
            next_id: symbols.len(),
            next_result: 0,
            used_names: symbols
                .iter()
                .map(|symbol| symbol.scratch_name.clone())
                .collect(),
        }
    }

    fn result_symbol(&mut self, symbols: &mut Vec<Symbol>, ty: Type) -> Symbol {
        self.generated_symbol(symbols, "result", ty)
    }

    /// A generated variable, or a sprite-local Scratch list when `ty` is an array.
    fn generated_symbol(&mut self, symbols: &mut Vec<Symbol>, kind: &str, ty: Type) -> Symbol {
        self.next_result += 1;
        let base = format!("__rake_{kind}_{:04}", self.next_result);
        let mut scratch_name = base.clone();
        let mut suffix = 2;
        while self.used_names.contains(&scratch_name) {
            scratch_name = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.used_names.push(scratch_name.clone());
        self.next_id += 1;
        let symbol_id = format!("v{:019x}", self.next_id);
        let symbol = Symbol {
            source_name: base,
            scratch_name,
            ty,
            mutable: false,
            visibility: Visibility::Public,
            id: symbol_id.clone(),
            semantic_id: symbol_id,
            argument_id: None,
            storage: StorageClass::Target,
            sprite: false,
            initial_value: if ty.is_array() { json!([]) } else { json!(0) },
        };
        symbols.push(symbol.clone());
        symbol
    }
}

/// `array.method(arguments...)` as a statement on a resolved array symbol.
fn array_command(token: &Token, array: &Symbol, method: ArrayMethod, arguments: Vec<Expr>) -> Stmt {
    Stmt::ArrayCall {
        token: token.clone(),
        array: Expr {
            kind: ExprKind::Name {
                value: array.source_name.clone(),
                symbol: Some(array.clone()),
            },
            token: token.clone(),
            ty: Some(array.ty),
        },
        method,
        arguments,
    }
}

/// Whether evaluating `expression` reads the variable or array with `symbol_id`.
fn expression_reads_symbol(expression: &Expr, symbol_id: &str) -> bool {
    let reads = |expression: &Expr| expression_reads_symbol(expression, symbol_id);
    match &expression.kind {
        ExprKind::Name { symbol, .. } => symbol.as_ref().is_some_and(|symbol| symbol.id == symbol_id),
        ExprKind::Unary { operand, .. } | ExprKind::Convert { operand, .. } => reads(operand),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Index {
            object: left,
            index: right,
        } => reads(left) || reads(right),
        ExprKind::Member { object, .. } => reads(object),
        ExprKind::ArrayLiteral(items) => items.iter().any(reads),
        ExprKind::ArrayCall { array, arguments, .. } => reads(array) || arguments.iter().any(reads),
        ExprKind::Call { receiver, arguments, .. } => {
            receiver.as_deref().is_some_and(reads) || arguments.iter().any(reads)
        }
        ExprKind::ObjectInit { arguments, .. } => arguments.iter().any(reads),
        // Lowering replaces calls and matches with generated variables before this check.
        ExprKind::Match { .. } => true,
        ExprKind::Number(_)
        | ExprKind::Boolean(_)
        | ExprKind::Text(_)
        | ExprKind::ScratchListInit
        | ExprKind::EnumValue { .. } => false,
    }
}

/// The Scratch list contents of a module-scope `const` array whose items are all
/// literals. Such arrays are written into the project and need no runtime setup.
fn prefilled_array_items(symbol: &Symbol, initializer: &Expr) -> Option<Value> {
    let module_scope = symbol.storage == StorageClass::Project || symbol.sprite;
    if symbol.mutable || !module_scope || !symbol.ty.is_array() {
        return None;
    }
    let ExprKind::ArrayLiteral(items) = &initializer.kind else {
        return None;
    };
    items
        .iter()
        .map(|item| match &item.kind {
            ExprKind::Boolean(value) => Some(json!(value)),
            ExprKind::EnumValue { value, .. } => Some(json!(value)),
            ExprKind::Unary { operator, operand } if operator == "-" => match &operand.kind {
                ExprKind::Number(value) => value
                    .parse::<i64>()
                    .map(|number| json!(-number))
                    .ok()
                    .or_else(|| constant_field_value(item).map(|(_, value)| value)),
                _ => None,
            },
            _ => constant_field_value(item).map(|(_, value)| value),
        })
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}

/// Lower `var items: Array<T> = value` and `items = value` into clear, push,
/// and copy steps. Arrays have value semantics: assignment copies the items.
fn lower_array_assignment(
    statement: &mut Stmt,
    symbols: &mut Vec<Symbol>,
    allocator: &mut GeneratedSymbolAllocator,
) -> Result<Option<Vec<Stmt>>, String> {
    let declaration = matches!(statement, Stmt::VarDecl { .. });
    let (token, target, value) = match statement {
        Stmt::VarDecl {
            token,
            symbol: Some(symbol),
            initializer,
            ..
        }
        | Stmt::Assign {
            token,
            symbol: Some(symbol),
            value: initializer,
            ..
        } if symbol.ty.is_array() => (token.clone(), symbol.clone(), initializer),
        _ => return Ok(None),
    };
    if declaration && prefilled_array_items(&target, value).is_some() {
        return Ok(Some(Vec::new()));
    }
    let mut output = Vec::new();
    match &mut value.kind {
        ExprKind::ArrayLiteral(items) => {
            for item in items.iter_mut() {
                lower_expression(item, &mut output, symbols, allocator)?;
            }
            // `items = [items[1], items[0]]` must read the old items before clearing them.
            let reads_target = items.iter().any(|item| expression_reads_symbol(item, &target.id));
            let destination = if reads_target {
                allocator.generated_symbol(symbols, "array", target.ty)
            } else {
                target.clone()
            };
            output.push(array_command(&token, &destination, ArrayMethod::Clear, Vec::new()));
            for item in items.iter() {
                output.push(array_command(&token, &destination, ArrayMethod::Push, vec![item.clone()]));
            }
            if reads_target {
                let counter = allocator.generated_symbol(symbols, "index", Type::Int);
                output.push(Stmt::ArrayCopy {
                    token,
                    source: destination,
                    target,
                    counter,
                });
            }
        }
        ExprKind::Name {
            symbol: Some(source),
            ..
        } => {
            if source.id != target.id {
                let counter = allocator.generated_symbol(symbols, "index", Type::Int);
                output.push(Stmt::ArrayCopy {
                    token,
                    source: source.clone(),
                    target,
                    counter,
                });
            }
        }
        _ => return Err("internal error: unsupported array value".to_string()),
    }
    Ok(Some(output))
}

fn lower_function_calls(
    statements: &mut Vec<Stmt>,
    symbols: &mut Vec<Symbol>,
) -> Result<(), String> {
    let mut allocator = GeneratedSymbolAllocator::new(symbols);
    lower_statement_list(statements, symbols, &mut allocator)
}

fn lower_statement_list(
    statements: &mut Vec<Stmt>,
    symbols: &mut Vec<Symbol>,
    allocator: &mut GeneratedSymbolAllocator,
) -> Result<(), String> {
    let source_statements = std::mem::take(statements);
    let mut lowered = Vec::new();
    for mut statement in source_statements {
        if let Some(replacement) = lower_array_assignment(&mut statement, symbols, allocator)? {
            lowered.extend(replacement);
            continue;
        }
        let mut before = Vec::new();
        match &mut statement {
            Stmt::IndexAssign { index, value, .. } => {
                lower_expression(index, &mut before, symbols, allocator)?;
                lower_expression(value, &mut before, symbols, allocator)?;
            }
            Stmt::ArrayCall { arguments, .. } => {
                for argument in arguments {
                    lower_expression(argument, &mut before, symbols, allocator)?;
                }
            }
            Stmt::ArrayCopy { .. } => {}
            Stmt::Use { .. } | Stmt::Class { .. } | Stmt::Enum { .. } | Stmt::Send { .. } => {}
            Stmt::Namespace { body, .. } => {
                lower_statement_list(body, symbols, allocator)?;
            }
            Stmt::Function { body, .. } => {
                lower_statement_list(body, symbols, allocator)?;
            }
            Stmt::Event { body, .. } => {
                lower_statement_list(body, symbols, allocator)?;
            }
            Stmt::Call { arguments, .. } => {
                for argument in arguments {
                    lower_expression(argument, &mut before, symbols, allocator)?;
                }
            }
            Stmt::VarDecl { initializer, .. } => {
                lower_expression(initializer, &mut before, symbols, allocator)?;
            }
            Stmt::Assign { value, .. }
            | Stmt::MemberAssign { value, .. }
            | Stmt::Return { value, .. } => {
                lower_expression(value, &mut before, symbols, allocator)?;
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                lower_expression(condition, &mut before, symbols, allocator)?;
                lower_statement_list(then_body, symbols, allocator)?;
                lower_statement_list(else_body, symbols, allocator)?;
            }
            Stmt::While {
                condition, body, ..
            } => {
                let mut refresh = Vec::new();
                lower_expression(condition, &mut refresh, symbols, allocator)?;
                lower_statement_list(body, symbols, allocator)?;
                body.extend(refresh.iter().cloned());
                before = refresh;
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                let replacement = lower_match(
                    scrutinee,
                    arms,
                    None,
                    symbols,
                    allocator,
                )?;
                lowered.extend(replacement);
                continue;
            }
        }
        lowered.extend(before);
        lowered.push(statement);
    }
    *statements = lowered;
    Ok(())
}

fn lower_expression(
    expression: &mut Expr,
    before: &mut Vec<Stmt>,
    symbols: &mut Vec<Symbol>,
    allocator: &mut GeneratedSymbolAllocator,
) -> Result<(), String> {
    match &mut expression.kind {
        ExprKind::Unary { operand, .. } | ExprKind::Convert { operand, .. } => {
            lower_expression(operand, before, symbols, allocator)?;
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Index {
            object: left,
            index: right,
        } => {
            lower_expression(left, before, symbols, allocator)?;
            lower_expression(right, before, symbols, allocator)?;
        }
        ExprKind::ObjectInit { arguments, .. }
        | ExprKind::ArrayLiteral(arguments)
        | ExprKind::ArrayCall { arguments, .. } => {
            for argument in arguments {
                lower_expression(argument, before, symbols, allocator)?;
            }
        }
        ExprKind::Call {
            name,
            receiver,
            arguments,
            info,
            builtin,
        } => {
            if let Some(receiver) = receiver {
                lower_expression(receiver, before, symbols, allocator)?;
            }
            for argument in arguments.iter_mut() {
                lower_expression(argument, before, symbols, allocator)?;
            }
            if builtin.is_some() {
                return Ok(());
            }
            let info = info
                .clone()
                .ok_or_else(|| "internal error: unresolved function call".to_string())?;
            let return_symbol = info.return_symbol.clone().ok_or_else(|| {
                "internal error: function call has no return variable".to_string()
            })?;
            let ty = info
                .return_type
                .ok_or_else(|| "internal error: function call has no return type".to_string())?;
            let result_symbol = allocator.result_symbol(symbols, ty);
            let token = expression.token.clone();
            before.push(Stmt::Call {
                token: token.clone(),
                name: name.clone(),
                receiver: None,
                arguments: arguments.clone(),
                info: Some(info),
                builtin: None,
            });
            let returned_value = Expr {
                kind: ExprKind::Name {
                    value: return_symbol.source_name.clone(),
                    symbol: Some(return_symbol),
                },
                token: token.clone(),
                ty: Some(ty),
            };
            before.push(Stmt::Assign {
                token: token.clone(),
                name: result_symbol.source_name.clone(),
                operator: "=".to_string(),
                value: returned_value,
                symbol: Some(result_symbol.clone()),
            });
            expression.kind = ExprKind::Name {
                value: result_symbol.source_name.clone(),
                symbol: Some(result_symbol),
            };
            expression.ty = Some(ty);
        }
        ExprKind::Match { scrutinee, arms } => {
            let ty = expression
                .ty
                .ok_or_else(|| "internal error: untyped match expression".to_string())?;
            let result_symbol = allocator.result_symbol(symbols, ty);
            let mut statements = lower_match(
                scrutinee,
                arms,
                Some(result_symbol.clone()),
                symbols,
                allocator,
            )?;
            before.append(&mut statements);
            expression.kind = ExprKind::Name {
                value: result_symbol.source_name.clone(),
                symbol: Some(result_symbol),
            };
        }
        ExprKind::Member { .. }
        | ExprKind::Number(_)
        | ExprKind::Boolean(_)
        | ExprKind::Text(_)
        | ExprKind::ScratchListInit
        | ExprKind::EnumValue { .. }
        | ExprKind::Name { .. } => {}
    }
    Ok(())
}

fn lower_match(
    scrutinee: &mut Expr,
    arms: &mut [MatchArm],
    result_symbol: Option<Symbol>,
    symbols: &mut Vec<Symbol>,
    allocator: &mut GeneratedSymbolAllocator,
) -> Result<Vec<Stmt>, String> {
    let mut statements = Vec::new();
    lower_expression(scrutinee, &mut statements, symbols, allocator)?;

    let match_symbol = allocator.result_symbol(
        symbols,
        scrutinee
            .ty
            .ok_or_else(|| "internal error: untyped match scrutinee".to_string())?,
    );
    statements.push(Stmt::Assign {
        token: scrutinee.token.clone(),
        name: match_symbol.source_name.clone(),
        operator: "=".to_string(),
        value: scrutinee.clone(),
        symbol: Some(match_symbol.clone()),
    });

    let mut fallback = Vec::new();
    for arm in arms.iter_mut().rev() {
        let arm_statements = match &mut arm.body {
            MatchArmBody::Expression(expression) => {
                let mut arm_statements = Vec::new();
                lower_expression(expression, &mut arm_statements, symbols, allocator)?;
                if let Some(result_symbol) = &result_symbol {
                    arm_statements.push(Stmt::Assign {
                        token: expression.token.clone(),
                        name: result_symbol.source_name.clone(),
                        operator: "=".to_string(),
                        value: expression.clone(),
                        symbol: Some(result_symbol.clone()),
                    });
                }
                arm_statements
            }
            MatchArmBody::Block(body) => {
                lower_statement_list(body, symbols, allocator)?;
                body.clone()
            }
        };
        match &arm.pattern {
            MatchPattern::Wildcard(_) => fallback = arm_statements,
            MatchPattern::Value(pattern) => {
                let condition = make_binary(
                    "==",
                    Expr {
                        kind: ExprKind::Name {
                            value: match_symbol.source_name.clone(),
                            symbol: Some(match_symbol.clone()),
                        },
                        token: scrutinee.token.clone(),
                        ty: Some(match_symbol.ty),
                    },
                    pattern.clone(),
                    arm.token.clone(),
                );
                fallback = vec![Stmt::If {
                    condition,
                    then_body: arm_statements,
                    else_body: fallback,
                }];
            }
        }
    }
    statements.extend(fallback);
    Ok(statements)
}
