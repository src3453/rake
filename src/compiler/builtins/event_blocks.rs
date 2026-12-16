#[derive(Clone, Copy, Debug)]
pub struct BuiltinEventDescription {
    pub name: &'static str,
    pub member: &'static str,
    pub signature: &'static str,
    pub description: &'static str,
    /// The Scratch extension ID that owns a hat block, or `None` for a standard event.
    pub extension: Option<&'static str>,
    /// Each selector argument as (name, `"text"` or `"number"`).
    pub parameters: &'static [(&'static str, &'static str)],
}

/// How a generated hat block is written: its opcode and one input per selector argument.
struct ExtensionEventBlock {
    name: &'static str,
    opcode: &'static str,
    arguments: &'static [ExtensionEventArgument],
}

struct ExtensionEventArgument {
    input: &'static str,
    /// The (shadow menu opcode, menu field) of a menu argument.
    menu: Option<(&'static str, &'static str)>,
    default: &'static str,
    number: bool,
}

fn extension_event_block(name: &str) -> Option<&'static ExtensionEventBlock> {
    GENERATED_EVENT_BLOCKS.iter().find(|block| block.name == name)
}

fn extension_event_block_for_opcode(opcode: &str) -> Option<&'static ExtensionEventBlock> {
    GENERATED_EVENT_BLOCKS.iter().find(|block| block.opcode == opcode)
}

pub fn builtin_event_descriptions() -> &'static [BuiltinEventDescription] {
    static ALL: std::sync::OnceLock<Vec<BuiltinEventDescription>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        STANDARD_EVENT_DESCRIPTIONS
            .iter()
            .chain(GENERATED_EVENT_DESCRIPTIONS)
            .copied()
            .collect()
    })
}

const STANDARD_EVENT_DESCRIPTIONS: &[BuiltinEventDescription] = &[
    BuiltinEventDescription {
        name: "Scratch.Events.greenFlag",
        member: "greenFlag",
        signature: "greenFlag",
        description: "Run when the green flag is clicked.",
        extension: None,
        parameters: &[],
    },
    BuiltinEventDescription {
        name: "Scratch.Events.keyPressed",
        member: "keyPressed",
        signature: "keyPressed(key: text)",
        description: "Run when the selected key is pressed.",
        extension: None,
        parameters: &[("key", "text")],
    },
    BuiltinEventDescription {
        name: "Scratch.Events.backdropSwitchedTo",
        member: "backdropSwitchedTo",
        signature: "backdropSwitchedTo(backdrop: text)",
        description: "Run when the selected backdrop is active.",
        extension: None,
        parameters: &[("backdrop", "text")],
    },
    BuiltinEventDescription {
        name: "Scratch.Events.spriteClicked",
        member: "spriteClicked",
        signature: "spriteClicked",
        description: "Run when this sprite is clicked.",
        extension: None,
        parameters: &[],
    },
    BuiltinEventDescription {
        name: "Scratch.Events.cloneStart",
        member: "cloneStart",
        signature: "cloneStart",
        description: "Run when this clone starts.",
        extension: None,
        parameters: &[],
    },
];

fn builtin_event(name: &str) -> Option<&'static BuiltinEventDescription> {
    builtin_event_descriptions()
        .iter()
        .find(|event| event.name == name)
}

fn event_blocks() -> Vec<BuiltinBlock> {
    vec![
        builtin_block_entry(
            "Scratch.Events.broadcast",
            "event_broadcast",
            None,
            vec![builtin_menu_arg(
                "message",
                "BROADCAST_INPUT",
                "event_broadcast_menu",
                "BROADCAST_OPTION",
                "message1",
            )],
            vec![],
            "Broadcast a message to event scripts.",
        ),
        builtin_block_entry(
            "Scratch.Events.broadcastAndWait",
            "event_broadcastandwait",
            None,
            vec![builtin_menu_arg(
                "message",
                "BROADCAST_INPUT",
                "event_broadcast_menu",
                "BROADCAST_OPTION",
                "message1",
            )],
            vec![],
            "Broadcast a message and wait for receiving scripts to finish.",
        ),
    ]
}
