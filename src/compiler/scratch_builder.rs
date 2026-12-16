struct ScratchBuilder {
    blocks: Map<String, Value>,
    broadcasts: Map<String, Value>,
    next_id: usize,
    top_level_count: usize,
}

impl ScratchBuilder {
    fn new() -> Self {
        Self {
            blocks: Map::new(),
            broadcasts: Map::new(),
            next_id: 0,
            top_level_count: 0,
        }
    }
    fn next_id(&mut self) -> String {
        self.next_id += 1;
        format!("b{:019x}", self.next_id)
    }

    fn broadcast_id(&mut self, name: &str) -> String {
        if let Some((id, _)) = self
            .broadcasts
            .iter()
            .find(|(_, value)| value.as_str() == Some(name))
        {
            return id.clone();
        }
        let id = format!("broadcast_{:019x}", self.broadcasts.len() + 1);
        self.broadcasts.insert(id.clone(), json!(name));
        id
    }

    fn block(
        &mut self,
        opcode: &str,
        parent: Option<&str>,
        top_level: bool,
        fields: Value,
    ) -> String {
        let id = self.next_id();
        let mut block = json!({
            "opcode": opcode, "next": null, "parent": parent, "inputs": {}, "fields": fields,
            "shadow": false, "topLevel": top_level,
        });
        if top_level {
            self.top_level_count += 1;
            block["x"] = json!(24);
            block["y"] = json!(24 + (self.top_level_count - 1) * 120);
        }
        self.blocks.insert(id.clone(), block);
        id
    }

    fn input(&mut self, block_id: &str, name: &str, value: Value) {
        self.blocks.get_mut(block_id).unwrap()["inputs"][name] = value;
    }

    fn emit_message_send(&mut self, message: &str, parent: &str) -> String {
        let id = self.block("event_broadcast", Some(parent), false, json!({}));
        let broadcast_id = self.broadcast_id(message);
        let menu_id = self.block(
            "event_broadcast_menu",
            Some(&id),
            false,
            json!({"BROADCAST_OPTION": [message, broadcast_id]}),
        );
        self.blocks.get_mut(&menu_id).unwrap()["shadow"] = json!(true);
        self.input(&id, "BROADCAST_INPUT", json!([1, menu_id]));
        id
    }

    fn emit_event_script(&mut self, event: &Stmt, leading: &[Stmt]) -> Result<(), String> {
        let Stmt::Event {
            kind: Some(kind), body, ..
        } = event
        else {
            return Err("internal error: unresolved event declaration".to_string());
        };
        let mut fields = Map::new();
        let opcode = match kind {
            EventKind::GreenFlag => "event_whenflagclicked",
            EventKind::KeyPressed(key) => {
                fields.insert("KEY_OPTION".to_string(), json!([key, null]));
                "event_whenkeypressed"
            }
            EventKind::Message(message) => {
                let id = self.broadcast_id(message);
                fields.insert("BROADCAST_OPTION".to_string(), json!([message, id]));
                "event_whenbroadcastreceived"
            }
            EventKind::SpriteClicked => "event_whenthisspriteclicked",
            EventKind::CloneStart => "control_start_as_clone",
            EventKind::Extension { name, .. } => extension_event_block(name)
                .ok_or_else(|| format!("internal error: unknown extension event {name}"))?
                .opcode,
            EventKind::BackdropSwitchedTo(backdrop) => {
                fields.insert("BACKDROP".to_string(), json!([backdrop, null]));
                "event_whenbackdropswitchesto"
            }
        };
        let hat = self.block(opcode, None, true, Value::Object(fields));
        if let EventKind::Extension { name, values } = kind {
            let block = extension_event_block(name).expect("checked above");
            for (value, argument) in values.iter().zip(block.arguments) {
                let input = match argument.menu {
                    Some((menu_opcode, field)) => {
                        let menu_id = self.block(menu_opcode, Some(&hat), false, json!({ field: [value, null] }));
                        self.blocks.get_mut(&menu_id).unwrap()["shadow"] = json!(true);
                        json!([1, menu_id])
                    }
                    None if argument.number => json!([1, [4, value]]),
                    None => json!([1, [10, value]]),
                };
                self.input(&hat, argument.input, input);
            }
        }
        let mut script_body = leading.to_vec();
        script_body.extend(body.iter().cloned());
        let first = self.sequence(&script_body, &hat, None)?;
        self.blocks.get_mut(&hat).unwrap()["next"] = json!(first);
        Ok(())
    }

    fn emit_builtin(
        &mut self,
        builtin: &BuiltinBlock,
        arguments: &[Expr],
        parent: &str,
    ) -> Result<String, String> {
        let mut fields = builtin
            .fields
            .iter()
            .map(|(name, value)| (name.to_string(), json!([value, null])))
            .collect::<Map<String, Value>>();
        let id = self.block(
            builtin.opcode,
            Some(parent),
            false,
            Value::Object(Map::new()),
        );
        for (argument, spec) in arguments.iter().zip(&builtin.arguments) {
            if spec.kind == BuiltinInputKind::List {
                let ExprKind::Name {
                    symbol: Some(list), ..
                } = &argument.kind
                else {
                    return Err("internal error: unresolved Scratch list argument".to_string());
                };
                if list.storage != StorageClass::ProjectList {
                    return Err(
                        "internal error: Scratch list argument is not a project list".to_string(),
                    );
                }
                fields.insert("LIST".to_string(), json!([list.scratch_name, list.id]));
                continue;
            }
            let input = if let Some(menu) = &spec.menu {
                let (selection, literal_selection) = match &argument.kind {
                    ExprKind::Text(value) => (value.as_str(), true),
                    ExprKind::Number(value) => (value.as_str(), true),
                    _ => (menu.default, false),
                };
                let field_value = if menu.opcode == "event_broadcast_menu" {
                    json!([selection, self.broadcast_id(selection)])
                } else {
                    json!([selection, null])
                };
                let mut menu_fields = Map::new();
                menu_fields.insert(menu.field.to_string(), field_value);
                let menu_id = self.block(menu.opcode, Some(&id), false, Value::Object(menu_fields));
                self.blocks.get_mut(&menu_id).unwrap()["shadow"] = json!(true);
                if literal_selection {
                    json!([1, menu_id])
                } else {
                    let reporter = self.reporter(argument, &id)?;
                    json!([3, reporter, menu_id])
                }
            } else {
                match spec.kind {
                    BuiltinInputKind::Boolean => self.boolean_input(argument, &id)?,
                    BuiltinInputKind::Color => {
                        if let ExprKind::Text(value) = &argument.kind {
                            json!([1, [9, value]])
                        } else {
                            let reporter = self.reporter(argument, &id)?;
                            json!([3, reporter, [9, "#000000"]])
                        }
                    }
                    BuiltinInputKind::Note => {
                        if let ExprKind::Number(value) = &argument.kind {
                            json!([1, [7, value]])
                        } else {
                            json!([3, self.reporter(argument, &id)?, [7, "60"]])
                        }
                    }
                    BuiltinInputKind::Value => self.value_input(argument, &id)?,
                    BuiltinInputKind::List => unreachable!("handled as a Scratch LIST field"),
                }
            };
            self.input(&id, spec.input, input);
        }
        self.blocks.get_mut(&id).unwrap()["fields"] = Value::Object(fields);
        Ok(id)
    }

    fn sequence(
        &mut self,
        statements: &[Stmt],
        parent: &str,
        function: Option<&FunctionInfo>,
    ) -> Result<Option<String>, String> {
        let mut first = None;
        let mut previous: Option<String> = None;
        for statement in statements {
            if matches!(
                statement,
                Stmt::Function { .. }
                    | Stmt::Event { .. }
                    | Stmt::Class { .. }
                    | Stmt::Enum { .. }
                    | Stmt::Namespace { .. }
                    | Stmt::Use { .. }
            ) {
                continue;
            }
            if matches!(statement, Stmt::VarDecl { symbol: Some(symbol), .. }
                if symbol.storage == StorageClass::ProjectList)
            {
                continue;
            }
            if matches!(statement, Stmt::VarDecl {
                symbol: Some(symbol), object_fields, initializer, ..
            } if symbol.storage == StorageClass::ObjectBinding
                && object_fields.is_empty()
                && !matches!(&initializer.kind, ExprKind::ObjectInit { constructor: Some(_), .. }))
            {
                continue;
            }
            let statement_parent = previous.as_deref().unwrap_or(parent);
            let current = if let Some(function) = function.filter(|info| info.return_type.is_some())
            {
                let completion = function.completed_symbol.as_ref().ok_or_else(|| {
                    "internal error: missing function completion variable".to_string()
                })?;
                let guard = self.block("control_if", Some(statement_parent), false, json!({}));
                let completed = Expr {
                    kind: ExprKind::Name {
                        value: completion.source_name.clone(),
                        symbol: Some(completion.clone()),
                    },
                    token: Token::new(TokenKind::Identifier, "return", 1, 1),
                    ty: Some(Type::Bool),
                };
                let not_completed =
                    make_unary("!", completed, Token::new(TokenKind::Symbol, "!", 1, 1));
                let condition = self.boolean_input(&not_completed, &guard)?;
                self.input(&guard, "CONDITION", condition);
                let inner = self.statement(statement, &guard, Some(function))?;
                self.input(&guard, "SUBSTACK", json!([2, inner]));
                guard
            } else {
                self.statement(statement, statement_parent, function)?
            };
            if let Some(previous_id) = previous.as_ref() {
                self.blocks.get_mut(previous_id).unwrap()["next"] = json!(current);
            }
            if first.is_none() {
                first = Some(current.clone());
            }
            // A statement may emit a chain of blocks; continue after its last one.
            previous = Some(self.chain_tail(&current));
        }
        Ok(first)
    }

    /// The last block of the stack that starts at `id`.
    fn chain_tail(&self, id: &str) -> String {
        let mut tail = id.to_string();
        while let Some(next) = self.blocks[&tail]["next"].as_str() {
            tail = next.to_string();
        }
        tail
    }

    /// Scratch's `LIST` field for the list that stores an array variable.
    fn array_list_field(array: &Expr) -> Result<Value, String> {
        match &array.kind {
            ExprKind::Name {
                symbol: Some(symbol),
                ..
            } if symbol.ty.is_array() => Ok(json!({"LIST": [symbol.scratch_name, symbol.id]})),
            _ => Err("internal error: unresolved array reference".to_string()),
        }
    }

    /// A list block on an array, such as `data_addtolist`.
    fn array_block(&mut self, opcode: &str, array: &Expr, parent: &str) -> Result<String, String> {
        let fields = Self::array_list_field(array)?;
        Ok(self.block(opcode, Some(parent), false, fields))
    }

    /// The Scratch input for a 0-based Rake index, converted to Scratch's 1-based
    /// index. Literal indices are converted at compile time.
    fn one_based_index_input(&mut self, index: &Expr, parent: &str) -> Result<Value, String> {
        if let ExprKind::Number(value) = &index.kind {
            if let Ok(number) = value.parse::<i64>() {
                return Ok(json!([1, [7, (number + 1).to_string()]]));
            }
        }
        let mut one_based = make_binary(
            "+",
            index.clone(),
            Expr {
                kind: ExprKind::Number("1".to_string()),
                token: index.token.clone(),
                ty: Some(Type::Int),
            },
            index.token.clone(),
        );
        one_based.ty = Some(Type::Int);
        let reporter = self.reporter(&one_based, parent)?;
        Ok(json!([3, reporter, [7, "1"]]))
    }

    /// Emit `item (index + 1) of list`, comparing bool items like bool variables.
    fn array_item_reporter(&mut self, array: &Expr, index: &Expr, parent: &str) -> Result<String, String> {
        let boolean = matches!(array.ty, Some(Type::Array(ArrayElement::Bool)));
        let item_parent = if boolean {
            self.block("operator_equals", Some(parent), false, json!({}))
        } else {
            parent.to_string()
        };
        let item = self.array_block("data_itemoflist", array, &item_parent)?;
        let index_input = self.one_based_index_input(index, &item)?;
        self.input(&item, "INDEX", index_input);
        if !boolean {
            return Ok(item);
        }
        self.input(&item_parent, "OPERAND1", json!([3, item, [10, ""]]));
        self.input(&item_parent, "OPERAND2", json!([1, [10, "1"]]));
        Ok(item_parent)
    }

    fn array_statement(
        &mut self,
        array: &Expr,
        method: ArrayMethod,
        arguments: &[Expr],
        parent: &str,
    ) -> Result<String, String> {
        let (opcode, index, value) = match (method, arguments) {
            (ArrayMethod::Push, [value]) => ("data_addtolist", None, Some(value)),
            (ArrayMethod::Insert, [index, value]) => ("data_insertatlist", Some(index), Some(value)),
            (ArrayMethod::RemoveAt, [index]) => ("data_deleteoflist", Some(index), None),
            (ArrayMethod::Clear, []) => ("data_deletealloflist", None, None),
            _ => {
                return Err(format!(
                    "internal error: unsupported array command {}",
                    method.name()
                ));
            }
        };
        let id = self.array_block(opcode, array, parent)?;
        if let Some(index) = index {
            let input = self.one_based_index_input(index, &id)?;
            self.input(&id, "INDEX", input);
        }
        if let Some(value) = value {
            let input = self.value_input(value, &id)?;
            self.input(&id, "ITEM", input);
        }
        Ok(id)
    }

    /// Replace `target` with the items of `source`:
    /// delete all of target; set counter to 0; repeat length of source { change counter by 1; add item counter of source to target }.
    fn array_copy(
        &mut self,
        source: &Symbol,
        target: &Symbol,
        counter: &Symbol,
        token: &Token,
        parent: &str,
    ) -> Result<String, String> {
        let name = |symbol: &Symbol| Expr {
            kind: ExprKind::Name {
                value: symbol.source_name.clone(),
                symbol: Some(symbol.clone()),
            },
            token: token.clone(),
            ty: Some(symbol.ty),
        };
        let (source, target) = (name(source), name(target));
        let clear = self.array_block("data_deletealloflist", &target, parent)?;
        let reset = self.block(
            "data_setvariableto",
            Some(&clear),
            false,
            json!({"VARIABLE": [counter.scratch_name, counter.id]}),
        );
        self.input(&reset, "VALUE", json!([1, [10, "0"]]));
        self.blocks.get_mut(&clear).unwrap()["next"] = json!(reset);
        let repeat = self.block("control_repeat", Some(&reset), false, json!({}));
        self.blocks.get_mut(&reset).unwrap()["next"] = json!(repeat);
        let length = self.array_block("data_lengthoflist", &source, &repeat)?;
        self.input(&repeat, "TIMES", json!([3, length, [6, "10"]]));
        let step = self.block(
            "data_changevariableby",
            Some(&repeat),
            false,
            json!({"VARIABLE": [counter.scratch_name, counter.id]}),
        );
        self.input(&step, "VALUE", json!([1, [4, "1"]]));
        self.input(&repeat, "SUBSTACK", json!([2, step]));
        let add = self.array_block("data_addtolist", &target, &step)?;
        self.blocks.get_mut(&step).unwrap()["next"] = json!(add);
        let item = self.array_block("data_itemoflist", &source, &add)?;
        let position = self.variable_reporter(counter, &item);
        self.input(&item, "INDEX", json!([3, position, [7, "1"]]));
        self.input(&add, "ITEM", json!([3, item, [10, ""]]));
        Ok(clear)
    }

    fn procedure_mutation(info: &FunctionInfo) -> Value {
        let argument_ids = info
            .arguments
            .iter()
            .map(|argument| argument.id.clone())
            .collect::<Vec<_>>();
        let argument_names = info
            .arguments
            .iter()
            .map(|argument| argument.name.clone())
            .collect::<Vec<_>>();
        let argument_defaults = info
            .arguments
            .iter()
            .map(|argument| match argument.ty {
                Type::Bool => "false",
                Type::Text | Type::Any | Type::ScratchValue => "",
                Type::Int | Type::Float | Type::Class(_) | Type::Enum(_) => "0",
                Type::ScratchList | Type::Array(_) => unreachable!("lists cannot be procedure arguments"),
            })
            .collect::<Vec<_>>();
        json!({
            "tagName": "mutation",
            "children": [],
            "proccode": info.proccode,
            "argumentids": serde_json::to_string(&argument_ids).unwrap(),
            "argumentnames": serde_json::to_string(&argument_names).unwrap(),
            "argumentdefaults": serde_json::to_string(&argument_defaults).unwrap(),
            "warp": if info.warp { "true" } else { "false" }
        })
    }

    fn procedure_definition(&mut self, function: &Stmt) -> Result<(), String> {
        let Stmt::Function {
            body,
            info: Some(info),
            ..
        } = function
        else {
            return Err("internal error: unresolved function signature".to_string());
        };
        let definition = self.block("procedures_definition", None, true, json!({}));
        let prototype = self.block("procedures_prototype", Some(&definition), false, json!({}));
        self.blocks.get_mut(&prototype).unwrap()["shadow"] = json!(true);
        self.blocks.get_mut(&prototype).unwrap()["mutation"] = Self::procedure_mutation(info);
        self.input(&definition, "custom_block", json!([1, prototype]));
        for argument in &info.arguments {
            let opcode = if argument.ty == Type::Bool {
                "argument_reporter_boolean"
            } else {
                "argument_reporter_string_number"
            };
            let reporter = self.block(
                opcode,
                Some(&prototype),
                false,
                json!({"VALUE": [argument.name.clone(), null]}),
            );
            self.input(&prototype, &argument.id, json!([1, reporter]));
        }
        let first = if let Some(completion) = &info.completed_symbol {
            let initialize = self.block(
                "data_setvariableto",
                Some(&definition),
                false,
                json!({"VARIABLE": [completion.scratch_name, completion.id]}),
            );
            let value = Expr {
                kind: ExprKind::Boolean(false),
                token: Token::new(TokenKind::Identifier, "false", 1, 1),
                ty: Some(Type::Bool),
            };
            let input = self.value_input(&value, &initialize)?;
            self.input(&initialize, "VALUE", input);
            let first = self.sequence(body, &initialize, Some(info))?;
            self.blocks.get_mut(&initialize).unwrap()["next"] = json!(first);
            Some(initialize)
        } else {
            self.sequence(body, &definition, Some(info))?
        };
        self.blocks.get_mut(&definition).unwrap()["next"] = json!(first);
        Ok(())
    }

    fn statement(
        &mut self,
        statement: &Stmt,
        parent: &str,
        function: Option<&FunctionInfo>,
    ) -> Result<String, String> {
        match statement {
            Stmt::Return { value, .. } => {
                let function = function.ok_or_else(|| {
                    "internal error: return statement outside a function".to_string()
                })?;
                let completion = function.completed_symbol.as_ref().ok_or_else(|| {
                    "internal error: missing function completion variable".to_string()
                })?;
                let Some(return_symbol) = function.return_symbol.as_ref() else {
                    if !matches!(&value.kind, ExprKind::Name { value, .. } if value == "self") {
                        return Err("internal error: class constructor must return self".to_string());
                    }
                    let finish = self.block(
                        "data_setvariableto",
                        Some(parent),
                        false,
                        json!({"VARIABLE": [completion.scratch_name, completion.id]}),
                    );
                    let truth = Expr {
                        kind: ExprKind::Boolean(true),
                        token: Token::new(TokenKind::Identifier, "true", 1, 1),
                        ty: Some(Type::Bool),
                    };
                    let input = self.value_input(&truth, &finish)?;
                    self.input(&finish, "VALUE", input);
                    return Ok(finish);
                };
                let assign = self.block(
                    "data_setvariableto",
                    Some(parent),
                    false,
                    json!({"VARIABLE": [return_symbol.scratch_name, return_symbol.id]}),
                );
                let input = self.value_input(value, &assign)?;
                self.input(&assign, "VALUE", input);
                let finish = self.block(
                    "data_setvariableto",
                    Some(&assign),
                    false,
                    json!({"VARIABLE": [completion.scratch_name, completion.id]}),
                );
                let value = Expr {
                    kind: ExprKind::Boolean(true),
                    token: Token::new(TokenKind::Identifier, "true", 1, 1),
                    ty: Some(Type::Bool),
                };
                let input = self.value_input(&value, &finish)?;
                self.input(&finish, "VALUE", input);
                self.blocks.get_mut(&assign).unwrap()["next"] = json!(finish);
                Ok(assign)
            }
            Stmt::Call {
                arguments,
                info: Some(info),
                ..
            } => {
                let id = self.block("procedures_call", Some(parent), false, json!({}));
                self.blocks.get_mut(&id).unwrap()["mutation"] = Self::procedure_mutation(info);
                for (argument, parameter) in arguments.iter().zip(&info.arguments) {
                    let input = if parameter.ty == Type::Bool {
                        self.boolean_input(argument, &id)?
                    } else {
                        self.value_input(argument, &id)?
                    };
                    self.input(&id, &parameter.id, input);
                }
                Ok(id)
            }
            Stmt::Call {
                arguments,
                builtin: Some(builtin),
                ..
            } => self.emit_builtin(builtin, arguments, parent),
            Stmt::Send { message, .. } => Ok(self.emit_message_send(message, parent)),
            Stmt::Function { .. } | Stmt::Call { .. } => {
                Err("internal error: unresolved function call".to_string())
            }
            Stmt::VarDecl {
                object_fields,
                initializer,
                symbol:
                    Some(Symbol {
                        storage: StorageClass::ObjectBinding,
                        ..
                    }),
                ..
            } => {
                let mut first = None;
                let mut previous: Option<String> = None;
                for field in object_fields {
                    let parent_block = previous.as_deref().unwrap_or(parent);
                    let block = self.block(
                        "data_setvariableto",
                        Some(parent_block),
                        false,
                        json!({"VARIABLE": [field.scratch_name.clone(), field.id.clone()]}),
                    );
                    let value = if field.ty == Type::Bool {
                        Expr {
                            kind: ExprKind::Boolean(
                                field.initial_value.as_f64().unwrap_or(0.0) != 0.0,
                            ),
                            token: Token::new(
                                TokenKind::Identifier,
                                field.source_name.clone(),
                                1,
                                1,
                            ),
                            ty: Some(Type::Bool),
                        }
                    } else if field.ty == Type::Text {
                        Expr {
                            kind: ExprKind::Text(
                                field.initial_value.as_str().unwrap_or_default().to_string(),
                            ),
                            token: Token::new(TokenKind::String, field.source_name.clone(), 1, 1),
                            ty: Some(Type::Text),
                        }
                    } else {
                        Expr {
                            kind: ExprKind::Number(field.initial_value.to_string()),
                            token: Token::new(
                                TokenKind::Identifier,
                                field.source_name.clone(),
                                1,
                                1,
                            ),
                            ty: Some(field.ty),
                        }
                    };
                    let input = self.value_input(&value, &block)?;
                    self.input(&block, "VALUE", input);
                    if let Some(previous_id) = previous.as_ref() {
                        self.blocks.get_mut(previous_id).unwrap()["next"] = json!(block);
                    } else {
                        first = Some(block.clone());
                    }
                    previous = Some(block);
                }
                if let ExprKind::ObjectInit {
                    constructor: Some(constructor),
                    arguments,
                    ..
                } = &initializer.kind
                {
                    let parent_block = previous.as_deref().unwrap_or(parent);
                    let call = self.block("procedures_call", Some(parent_block), false, json!({}));
                    self.blocks.get_mut(&call).unwrap()["mutation"] =
                        Self::procedure_mutation(constructor);
                    for (argument, parameter) in arguments.iter().zip(&constructor.arguments) {
                        let input = if parameter.ty == Type::Bool {
                            self.boolean_input(argument, &call)?
                        } else {
                            self.value_input(argument, &call)?
                        };
                        self.input(&call, &parameter.id, input);
                    }
                    if let Some(previous_id) = previous.as_ref() {
                        self.blocks.get_mut(previous_id).unwrap()["next"] = json!(call);
                    } else {
                        first = Some(call.clone());
                    }
                }
                first.ok_or_else(|| "internal error: empty object initialization".to_string())
            }
            Stmt::VarDecl {
                initializer,
                symbol: Some(symbol),
                ..
            } => {
                let id = self.block(
                    "data_setvariableto",
                    Some(parent),
                    false,
                    json!({"VARIABLE": [symbol.scratch_name, symbol.id]}),
                );
                let value = self.value_input(initializer, &id)?;
                self.input(&id, "VALUE", value);
                Ok(id)
            }
            Stmt::Assign {
                token,
                operator,
                value,
                symbol: Some(symbol),
                ..
            }
            | Stmt::MemberAssign {
                token,
                operator,
                value,
                symbol: Some(symbol),
                ..
            } => {
                let id = self.block(
                    "data_setvariableto",
                    Some(parent),
                    false,
                    json!({"VARIABLE": [symbol.scratch_name, symbol.id]}),
                );
                let assigned = if let Some(binary) = compound_assignment_operator(operator) {
                    let left = Expr {
                        kind: ExprKind::Name {
                            value: symbol.source_name.clone(),
                            symbol: Some(symbol.clone()),
                        },
                        token: token.clone(),
                        ty: Some(symbol.ty),
                    };
                    Expr {
                        kind: ExprKind::Binary {
                            operator: binary.to_string(),
                            left: Box::new(left),
                            right: Box::new(value.clone()),
                        },
                        token: token.clone(),
                        ty: Some(symbol.ty),
                    }
                } else {
                    value.clone()
                };
                let input = self.value_input(&assigned, &id)?;
                self.input(&id, "VALUE", input);
                Ok(id)
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                let opcode = if else_body.is_empty() {
                    "control_if"
                } else {
                    "control_if_else"
                };
                let id = self.block(opcode, Some(parent), false, json!({}));
                let condition_input = self.boolean_input(condition, &id)?;
                self.input(&id, "CONDITION", condition_input);
                let then_first = self.sequence(then_body, &id, function)?;
                self.input(&id, "SUBSTACK", json!([2, then_first]));
                if !else_body.is_empty() {
                    let else_first = self.sequence(else_body, &id, function)?;
                    self.input(&id, "SUBSTACK2", json!([2, else_first]));
                }
                Ok(id)
            }
            Stmt::While {
                condition,
                body,
                token,
            } => {
                let id = self.block("control_repeat_until", Some(parent), false, json!({}));
                let negated = make_unary("!", condition.clone(), token.clone());
                let stop_condition = if let Some(completion) =
                    function.and_then(|info| info.completed_symbol.as_ref())
                {
                    let completed = Expr {
                        kind: ExprKind::Name {
                            value: completion.source_name.clone(),
                            symbol: Some(completion.clone()),
                        },
                        token: token.clone(),
                        ty: Some(Type::Bool),
                    };
                    make_binary("||", negated, completed, token.clone())
                } else {
                    negated
                };
                let condition_input = self.boolean_input(&stop_condition, &id)?;
                self.input(&id, "CONDITION", condition_input);
                let body_first = self.sequence(body, &id, function)?;
                self.input(&id, "SUBSTACK", json!([2, body_first]));
                Ok(id)
            }
            Stmt::Match { .. } => {
                Err("internal error: match statement was not lowered".to_string())
            }
            Stmt::ArrayCall {
                array,
                method,
                arguments,
                ..
            } => self.array_statement(array, *method, arguments, parent),
            Stmt::IndexAssign {
                token,
                array,
                index,
                operator,
                value,
            } => {
                let id = self.array_block("data_replaceitemoflist", array, parent)?;
                let index_input = self.one_based_index_input(index, &id)?;
                self.input(&id, "INDEX", index_input);
                let element = match array.ty {
                    Some(Type::Array(element)) => element.ty(),
                    _ => return Err("internal error: untyped array assignment".to_string()),
                };
                let assigned = if let Some(binary) = compound_assignment_operator(operator) {
                    let current = Expr {
                        kind: ExprKind::Index {
                            object: Box::new(array.clone()),
                            index: Box::new(index.clone()),
                        },
                        token: token.clone(),
                        ty: Some(element),
                    };
                    let mut updated = make_binary(binary, current, value.clone(), token.clone());
                    updated.ty = Some(element);
                    updated
                } else {
                    value.clone()
                };
                let input = self.value_input(&assigned, &id)?;
                self.input(&id, "ITEM", input);
                Ok(id)
            }
            Stmt::ArrayCopy {
                token,
                source,
                target,
                counter,
            } => self.array_copy(source, target, counter, token, parent),
            _ => Err("internal error: unresolved variable binding".to_string()),
        }
    }

    fn boolean_input(&mut self, expr: &Expr, parent: &str) -> Result<Value, String> {
        Ok(json!([2, self.reporter(expr, parent)?]))
    }

    fn value_input(&mut self, expr: &Expr, parent: &str) -> Result<Value, String> {
        if let ExprKind::Number(value) = &expr.kind {
            return Ok(json!([1, [4, value]]));
        }
        if let ExprKind::EnumValue { value, .. } = &expr.kind {
            return Ok(json!([1, [4, value.to_string()]]));
        }
        if let ExprKind::Text(value) = &expr.kind {
            return Ok(json!([1, [10, value]]));
        }
        if let ExprKind::Convert { target, operand } = &expr.kind {
            if conversion_is_identity(*target, operand.ty) {
                return self.value_input(operand, parent);
            }
        }
        let reporter = self.reporter(expr, parent)?;
        let shadow = match expr.ty {
            Some(Type::Int | Type::Float | Type::Enum(_)) => json!([4, 10]),
            _ => json!([10, ""]),
        };
        Ok(json!([3, reporter, shadow]))
    }

    fn reporter(&mut self, expr: &Expr, parent: &str) -> Result<String, String> {
        match &expr.kind {
            ExprKind::Number(value) => self.boolean_literal(value != "0", parent),
            ExprKind::EnumValue { .. } => Err("enum values are numeric shadow inputs, not reporters".to_string()),
            ExprKind::Boolean(value) => self.boolean_literal(*value, parent),
            ExprKind::Text(_) => {
                Err("text literals are Scratch shadow inputs, not reporters".to_string())
            }
            ExprKind::Member {
                symbol: Some(symbol),
                ..
            } if symbol.ty == Type::Bool => {
                let id = self.block("operator_equals", Some(parent), false, json!({}));
                let variable = self.variable_reporter(symbol, &id);
                self.input(&id, "OPERAND1", json!([3, variable, [10, ""]]));
                self.input(&id, "OPERAND2", json!([1, [10, "1"]]));
                Ok(id)
            }
            ExprKind::Member {
                symbol: Some(symbol),
                ..
            } => Ok(self.variable_reporter(symbol, parent)),
            ExprKind::Member { .. } => {
                Err("internal error: unresolved field reference".to_string())
            }
            ExprKind::ObjectInit { .. } => {
                Err("internal error: object constructor was not lowered".to_string())
            }
            ExprKind::ScratchListInit => Err(
                "internal error: Scratch list constructor is only valid in a declaration"
                    .to_string(),
            ),
            ExprKind::Name {
                symbol: Some(symbol),
                ..
            } if symbol.ty == Type::Bool && symbol.argument_id.is_some() => {
                Ok(self.variable_reporter(symbol, parent))
            }
            ExprKind::Name {
                symbol: Some(symbol),
                ..
            } if symbol.ty == Type::Bool => {
                let id = self.block("operator_equals", Some(parent), false, json!({}));
                let variable = self.variable_reporter(symbol, &id);
                self.input(&id, "OPERAND1", json!([3, variable, [10, ""]]));
                self.input(&id, "OPERAND2", json!([1, [10, "1"]]));
                Ok(id)
            }
            ExprKind::Name {
                symbol: Some(symbol),
                ..
            } if symbol.ty != Type::ScratchList && !symbol.ty.is_array() => {
                Ok(self.variable_reporter(symbol, parent))
            }
            ExprKind::Name {
                symbol: Some(_), ..
            } => Err("internal error: lists are not reporters".to_string()),
            ExprKind::Name { .. } => {
                Err("internal error: unresolved variable reference".to_string())
            }
            ExprKind::Unary { operator, operand } if operator == "!" => {
                let id = self.block("operator_not", Some(parent), false, json!({}));
                let input = self.boolean_input(operand, &id)?;
                self.input(&id, "OPERAND", input);
                Ok(id)
            }
            ExprKind::Unary { operator, operand } if operator == "-" => {
                let id = self.block("operator_subtract", Some(parent), false, json!({}));
                self.input(&id, "NUM1", json!([1, [4, "0"]]));
                let input = self.value_input(operand, &id)?;
                self.input(&id, "NUM2", input);
                Ok(id)
            }
            ExprKind::Unary { operator, .. } => Err(format!(
                "internal error: unsupported unary operator {operator:?}"
            )),
            ExprKind::Binary {
                operator,
                left,
                right,
            } if operator == "&&" || operator == "||" => {
                let opcode = if operator == "&&" {
                    "operator_and"
                } else {
                    "operator_or"
                };
                let id = self.block(opcode, Some(parent), false, json!({}));
                let left_input = self.boolean_input(left, &id)?;
                let right_input = self.boolean_input(right, &id)?;
                self.input(&id, "OPERAND1", left_input);
                self.input(&id, "OPERAND2", right_input);
                Ok(id)
            }
            ExprKind::Binary {
                operator,
                left,
                right,
            } if (operator == "==" || operator == "!=") && left.ty == Some(Type::Bool) => {
                let both_true = make_binary(
                    "&&",
                    (**left).clone(),
                    (**right).clone(),
                    expr.token.clone(),
                );
                let not_left = make_unary("!", (**left).clone(), expr.token.clone());
                let not_right = make_unary("!", (**right).clone(), expr.token.clone());
                let both_false = make_binary("&&", not_left, not_right, expr.token.clone());
                let equivalent = make_binary("||", both_true, both_false, expr.token.clone());
                if operator == "!=" {
                    self.reporter(&make_unary("!", equivalent, expr.token.clone()), parent)
                } else {
                    self.reporter(&equivalent, parent)
                }
            }
            ExprKind::Binary {
                operator,
                left,
                right,
            } if operator == "+" && left.ty == Some(Type::Text) => {
                let id = self.block("operator_join", Some(parent), false, json!({}));
                let left_input = self.value_input(left, &id)?;
                let right_input = self.value_input(right, &id)?;
                self.input(&id, "STRING1", left_input);
                self.input(&id, "STRING2", right_input);
                Ok(id)
            }
            ExprKind::Convert { target, operand } => self.conversion_reporter(*target, operand, parent),
            ExprKind::Index { object, index } if object.ty.is_some_and(Type::is_array) => {
                self.array_item_reporter(object, index, parent)
            }
            ExprKind::ArrayCall {
                array,
                method,
                arguments,
            } => match (method, arguments.as_slice()) {
                (ArrayMethod::Length, []) => self.array_block("data_lengthoflist", array, parent),
                (ArrayMethod::Contains, [value]) => {
                    let id = self.array_block("data_listcontainsitem", array, parent)?;
                    let input = self.value_input(value, &id)?;
                    self.input(&id, "ITEM", input);
                    Ok(id)
                }
                // Scratch returns a 1-based position or 0; Rake returns a 0-based index or -1.
                (ArrayMethod::IndexOf, [value]) => {
                    let id = self.block("operator_subtract", Some(parent), false, json!({}));
                    let position = self.array_block("data_itemnumoflist", array, &id)?;
                    let input = self.value_input(value, &position)?;
                    self.input(&position, "ITEM", input);
                    self.input(&id, "NUM1", json!([3, position, [4, "0"]]));
                    self.input(&id, "NUM2", json!([1, [4, "1"]]));
                    Ok(id)
                }
                _ => Err(format!(
                    "internal error: unsupported array query {}",
                    method.name()
                )),
            },
            ExprKind::ArrayLiteral(_) => {
                Err("internal error: array literals are only valid in array assignments".to_string())
            }
            ExprKind::Index { object, index } => {
                // Rake indexes text from 0; Scratch's letter block counts from 1.
                let id = self.block("operator_letter_of", Some(parent), false, json!({}));
                let letter = self.one_based_index_input(index, &id)?;
                self.input(&id, "LETTER", letter);
                let string = self.value_input(object, &id)?;
                self.input(&id, "STRING", string);
                Ok(id)
            }
            ExprKind::Binary {
                operator,
                left,
                right,
            } => {
                let (opcode, inverted) = match operator.as_str() {
                    "+" => ("operator_add", false),
                    "-" => ("operator_subtract", false),
                    "*" => ("operator_multiply", false),
                    "/" => ("operator_divide", false),
                    "%" => ("operator_mod", false),
                    "==" => ("operator_equals", false),
                    "!=" => ("operator_equals", true),
                    "<" => ("operator_lt", false),
                    "<=" => ("operator_gt", true),
                    ">" => ("operator_gt", false),
                    ">=" => ("operator_lt", true),
                    other => return Err(format!("internal error: unsupported operator {other:?}")),
                };
                let id = self.block(opcode, Some(parent), false, json!({}));
                let (first_name, second_name) =
                    if matches!(operator.as_str(), "+" | "-" | "*" | "/" | "%") {
                        ("NUM1", "NUM2")
                    } else {
                        ("OPERAND1", "OPERAND2")
                    };
                let left_input = self.value_input(left, &id)?;
                let right_input = self.value_input(right, &id)?;
                self.input(&id, first_name, left_input);
                self.input(&id, second_name, right_input);
                if inverted {
                    let not_id = self.block("operator_not", Some(parent), false, json!({}));
                    self.input(&not_id, "OPERAND", json!([2, id]));
                    self.blocks.get_mut(&id).unwrap()["parent"] = json!(not_id);
                    Ok(not_id)
                } else {
                    Ok(id)
                }
            }
            ExprKind::Call {
                arguments,
                builtin: Some(builtin),
                ..
            } => {
                if builtin.result.is_none() {
                    return Err(format!(
                        "internal error: Scratch command {:?} used as a reporter",
                        builtin.name
                    ));
                }
                self.emit_builtin(builtin, arguments, parent)
            }
            ExprKind::Call { .. } => {
                Err("internal error: function call was not lowered".to_string())
            }
            ExprKind::Match { .. } => {
                Err("internal error: match expression was not lowered".to_string())
            }
        }
    }

    /// Emit the Scratch blocks for `int(...)`, `float(...)`, `text(...)`, or `bool(...)`.
    fn conversion_reporter(
        &mut self,
        target: Type,
        operand: &Expr,
        parent: &str,
    ) -> Result<String, String> {
        if conversion_is_identity(target, operand.ty) {
            return self.reporter(operand, parent);
        }
        match target {
            // int(x) rounds toward negative infinity, like Scratch's floor block.
            Type::Int => {
                let id = self.block(
                    "operator_mathop",
                    Some(parent),
                    false,
                    json!({"OPERATOR": ["floor", null]}),
                );
                let input = self.value_input(operand, &id)?;
                self.input(&id, "NUM", input);
                Ok(id)
            }
            // Scratch reads numeric text as a number in arithmetic; `x + 0` makes it one.
            Type::Float => {
                let id = self.block("operator_add", Some(parent), false, json!({}));
                let input = self.value_input(operand, &id)?;
                self.input(&id, "NUM1", input);
                self.input(&id, "NUM2", json!([1, [4, "0"]]));
                Ok(id)
            }
            Type::Text => {
                let id = self.block("operator_join", Some(parent), false, json!({}));
                let input = self.value_input(operand, &id)?;
                self.input(&id, "STRING1", input);
                self.input(&id, "STRING2", json!([1, [10, ""]]));
                Ok(id)
            }
            Type::Bool => {
                let not_id = self.block("operator_not", Some(parent), false, json!({}));
                let equals_id = self.block("operator_equals", Some(&not_id), false, json!({}));
                let input = self.value_input(operand, &equals_id)?;
                self.input(&equals_id, "OPERAND1", input);
                self.input(&equals_id, "OPERAND2", json!([1, [10, "0"]]));
                self.input(&not_id, "OPERAND", json!([2, equals_id]));
                Ok(not_id)
            }
            other => Err(format!(
                "internal error: unsupported conversion to {}",
                other.name()
            )),
        }
    }

    fn variable_reporter(&mut self, symbol: &Symbol, parent: &str) -> String {
        if symbol.argument_id.is_some() {
            let opcode = if symbol.ty == Type::Bool {
                "argument_reporter_boolean"
            } else {
                "argument_reporter_string_number"
            };
            return self.block(
                opcode,
                Some(parent),
                false,
                json!({"VALUE": [symbol.source_name, null]}),
            );
        }
        self.block(
            "data_variable",
            Some(parent),
            false,
            json!({"VARIABLE": [symbol.scratch_name, symbol.id]}),
        )
    }

    fn boolean_literal(&mut self, value: bool, parent: &str) -> Result<String, String> {
        let id = self.block("operator_equals", Some(parent), false, json!({}));
        self.input(&id, "OPERAND1", json!([1, [10, "1"]]));
        self.input(
            &id,
            "OPERAND2",
            json!([1, [10, if value { "1" } else { "0" }]]),
        );
        Ok(id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolOccurrence {
    pub symbol_id: String,
    pub name: String,
    pub ty: String,
    pub mutable: bool,
    pub parameter: bool,
    pub function: bool,
    pub event_handler: bool,
    pub event_message: bool,
    pub class_symbol: bool,
    pub enum_symbol: bool,
    pub enum_variant: bool,
    pub enum_type_id: Option<u32>,
    pub namespace_symbol: bool,
    pub scratch_list: bool,
    pub private_member: bool,
    /// Declared with the `sprite` prefix.
    pub sprite: bool,
    pub line: u32,
    pub character: u32,
    pub length: u32,
    pub declaration: bool,
    pub modification: bool,
}

/// Whether a conversion needs no Scratch block because the value already has
/// the target representation.
fn conversion_is_identity(target: Type, source: Option<Type>) -> bool {
    matches!(
        (target, source),
        (Type::Int, Some(Type::Int | Type::Enum(_)))
            | (Type::Float, Some(Type::Int | Type::Float | Type::Enum(_)))
            | (Type::Text, Some(Type::Text))
            | (Type::Bool, Some(Type::Bool))
    )
}
