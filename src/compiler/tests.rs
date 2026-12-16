#[cfg(test)]
mod tests {
    use super::*;

    fn source_project(source: &str) -> (Value, Vec<(String, Vec<u8>)>) {
        let (project, assets, _) = compile_source(source).expect("compile source");
        (project, assets)
    }

    #[test]
    fn expands_parameterized_macros_before_type_checking() {
        let (project, _) = source_project(
            "macro! declare (name, value) { var name: int = value }\ndeclare!(score, (2 + 3))",
        );
        assert_eq!(project["targets"][0]["variables"].as_object().unwrap().len(), 1);
        assert!(compile_source("macro! bad (x) { var y: int = x }\nbad!()")
            .unwrap_err()
            .contains("expects 1 arguments, got 0"));
    }

    #[test]
    fn expands_nested_and_repeated_macro_calls() {
        let source = "macro! twice (value) { value + value }\nmacro! init (name, value) { var name: int = value }\ninit!(score, twice!(3))";
        let (project, _) = source_project(source);
        let variables = project["targets"][0]["variables"].as_object().unwrap();
        assert!(variables.values().any(|variable| variable[0] == "score"));
    }

    #[test]
    fn emits_sb3_with_control_flow_and_standard_blocks() {
        let (project, assets) = source_project(
            "var count: int = 0\nvar enabled: bool = true\nif enabled && count < 3 { count += 1 }\nwhile count < 3 { count = count + 1 }",
        );
        assert_eq!(project["targets"][0]["name"], "Stage");
        assert_eq!(project["targets"][1]["name"], "Sprite1");
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let opcodes: Vec<&str> = blocks
            .values()
            .map(|block| block["opcode"].as_str().unwrap())
            .collect();
        for opcode in [
            "event_whenflagclicked",
            "control_if",
            "control_repeat_until",
            "operator_and",
            "operator_lt",
            "operator_add",
        ] {
            assert!(opcodes.contains(&opcode), "missing opcode {opcode}");
        }
        assert_eq!(assets.len(), 2);
    }

    #[test]
    fn compiles_pen_and_music_extensions_for_both_runtime_profiles() {
        let source = r##"
use Scratch.Extension.Pen as Pen
use Scratch.Extension.Music as Music
Pen.clear()
Pen.setColor("#3366ff")
Pen.changeColorParamBy("color", 10)
Pen.setSizeTo(4)
Pen.down()
Pen.up()
Music.setInstrument(1)
Music.playDrumForBeats(2, 0.5)
Music.restForBeats(0.25)
Music.playNoteForBeats(60, 1)
Music.changeTempoBy(10)
Music.setTempoTo(120)
var tempo: float = Music.tempo()
"##;
        for runtime in [Runtime::Scratch, Runtime::TurboWarp] {
            let (project, _, _) = compile_source_for_runtime(source, runtime)
                .unwrap_or_else(|error| panic!("{} profile should compile: {error}", runtime.as_str()));
            assert_eq!(project["extensions"], json!(["music", "pen"]));
            let blocks = project["targets"][1]["blocks"].as_object().unwrap();
            let opcodes = blocks.values().filter_map(|block| block["opcode"].as_str()).collect::<Vec<_>>();
            for opcode in [
                "pen_clear", "pen_setPenColorToColor", "pen_changePenColorParamBy", "pen_setPenSizeTo",
                "pen_penDown", "pen_penUp", "music_setInstrument", "music_playDrumForBeats",
                "music_restForBeats", "music_playNoteForBeats", "music_changeTempo", "music_setTempo", "music_getTempo",
            ] {
                assert!(opcodes.contains(&opcode), "missing {opcode}");
            }
            assert!(blocks.values().any(|block| block["opcode"] == "pen_menu_colorParam"));
            assert!(blocks.values().any(|block| block["opcode"] == "music_menu_DRUM"));
            assert!(blocks.values().any(|block| block["opcode"] == "music_menu_INSTRUMENT"));
            assert!(blocks.values().any(|block| {
                block["opcode"] == "music_playNoteForBeats"
                    && block["inputs"]["NOTE"] == json!([1, [7, "60"]])
            }));
        }
        assert!(compile_source("use Scratch.Extension.Music as Music\nMusic.playNoteForBeats(\"C4\", 1)")
            .unwrap_err()
            .contains("numeric MIDI note"));
    }

    #[test]
    fn compiles_generated_scratch_extension_blocks() {
        let source = r##"
use Scratch.Extension.Text2Speech as TTS
use Scratch.Extension.Translate as Translate
use Scratch.Extension.Ev3 as Ev3
use Scratch.Extension.Boost as Boost
use Scratch.Extension.Microbit as Microbit
TTS.setVoice("TENOR")
TTS.speakAndWait(Translate.getTranslate("hello", "ja"))
var distance: float = Ev3.getDistance()
var seen: bool = Boost.seeingColor("red")
Boost.motorOnFor("A", 1.5)
Microbit.displayText("Hi")
"##;
        for runtime in [Runtime::Scratch, Runtime::TurboWarp] {
            let (project, _, _) = compile_source_for_runtime(source, runtime)
                .unwrap_or_else(|error| panic!("{} profile should compile: {error}", runtime.as_str()));
            assert_eq!(project["extensions"], json!(["boost", "ev3", "microbit", "text2speech", "translate"]));
            let blocks = project["targets"][1]["blocks"].as_object().unwrap();
            let find = |opcode: &str| blocks.values().find(|block| block["opcode"] == opcode).unwrap_or_else(|| panic!("missing {opcode}"));
            for opcode in [
                "text2speech_setVoice", "text2speech_speakAndWait", "translate_getTranslate", "ev3_getDistance",
                "boost_seeingColor", "boost_motorOnFor", "microbit_displayText",
            ] {
                find(opcode);
            }
            // Menu arguments are shadow blocks named after the menu, as scratch-vm builds them.
            let voice = find("text2speech_menu_voices");
            assert_eq!(voice["shadow"], json!(true));
            assert_eq!(voice["fields"]["voices"], json!(["TENOR", null]));
            assert_eq!(find("translate_menu_languages")["fields"]["languages"], json!(["ja", null]));
            assert_eq!(find("boost_menu_MOTOR_ID")["fields"]["MOTOR_ID"], json!(["A", null]));
        }
        // Reporter result types: Ev3.getDistance is a number, seeingColor a boolean.
        assert!(compile_source("use Scratch.Extension.Ev3 as Ev3\nvar distance: text = Ev3.getDistance()").is_err());
        assert!(compile_source("use Scratch.Extension.Boost as Boost\nvar seen: int = Boost.seeingColor(\"red\")").is_err());
        // Hat blocks are not callable.
        assert!(compile_source("use Scratch.Extension.Microbit as Microbit\nMicrobit.whenButtonPressed(\"A\")").is_err());
        // Argument counts are checked like every built-in block.
        assert!(compile_source("use Scratch.Extension.Text2Speech as TTS\nTTS.speakAndWait()")
            .unwrap_err()
            .contains("speakAndWait"));
    }

    #[test]
    fn extension_hat_blocks_compile_as_events() {
        let source = r##"
use Scratch.Extension.Microbit as Microbit
use Scratch.Extension.Ev3 as Ev3
use Scratch.Extension.Text2Speech as Speech
event Microbit.whenButtonPressed("A") {
    Speech.speakAndWait("hi")
}
event Ev3.whenDistanceLessThan(10) {
    Speech.speakAndWait("close")
}
event Scratch.Extension.Microbit.whenGesture("shaken") {
    Speech.speakAndWait("shaken")
}
"##;
        let (project, _, _) = compile_source(source).unwrap();
        assert_eq!(project["extensions"], json!(["ev3", "microbit", "text2speech"]));
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let hat = |opcode: &str| blocks.values().find(|block| block["opcode"] == opcode).unwrap_or_else(|| panic!("missing {opcode}"));
        let button = hat("microbit_whenButtonPressed");
        assert_eq!(button["topLevel"], json!(true));
        let menu = button["inputs"]["BTN"][1].as_str().unwrap();
        assert_eq!(blocks[menu]["opcode"], json!("microbit_menu_buttons"));
        assert_eq!(blocks[menu]["shadow"], json!(true));
        assert_eq!(blocks[menu]["fields"]["buttons"], json!(["A", null]));
        assert_eq!(hat("ev3_whenDistanceLessThan")["inputs"]["DISTANCE"], json!([1, [4, "10"]]));
        assert_eq!(hat("ev3_whenDistanceLessThan")["next"].is_string(), true);
        assert_eq!(blocks[hat("microbit_whenGesture")["inputs"]["GESTURE"][1].as_str().unwrap()]["fields"]["gestures"], json!(["shaken", null]));

        let error = |body: &str| compile_source(&format!("use Scratch.Extension.Ev3 as Ev3\nuse Scratch.Extension.Microbit as Microbit\n{body}")).unwrap_err();
        assert!(error("event Ev3.whenDistanceLessThan { }").contains("expects 1 selector value"));
        assert!(error("event Ev3.whenDistanceLessThan(\"far\") { }").contains("must be a number literal"));
        assert!(error("event Microbit.whenButtonPressed(\"A\", \"B\") { }").contains("expects 1 selector value"));
        assert!(error("var s: text = \"A\"\nevent Microbit.whenButtonPressed(s) { }").contains("literal"));
        // A menu choice may also be written as a number.
        assert!(compile_source("use Scratch.Extension.Ev3 as Ev3\nevent Ev3.whenButtonPressed(2) { }").is_ok());
    }

    #[test]
    fn turbowarp_only_extensions_need_the_turbowarp_runtime() {
        let source = "use Scratch.Extension.TurboWarp as TW\nvar key: text = TW.getLastKeyPressed()";
        let error = compile_source_for_runtime(source, Runtime::Scratch).unwrap_err();
        assert!(error.contains("\"tw\"") && error.contains("not available in the scratch runtime"), "{error}");
        let (project, _, _) = compile_source_for_runtime(source, Runtime::TurboWarp).unwrap();
        assert_eq!(project["extensions"], json!(["tw"]));
    }

    #[test]
    fn extension_ids_come_from_the_catalog_not_from_opcode_prefixes() {
        assert_eq!(extension_for_opcode("pen_penDown"), Some("pen"));
        assert_eq!(extension_for_opcode("music_menu_DRUM"), Some("music"));
        assert_eq!(extension_for_opcode("videoSensing_videoOn"), Some("videoSensing"));
        assert_eq!(extension_for_opcode("penguin_walk"), None);
        assert_eq!(extension_for_opcode("motion_movesteps"), None);
        for block in builtin_blocks() {
            if let Some(extension) = block.extension {
                assert_eq!(extension_for_opcode(block.opcode), Some(extension), "{}", block.name);
            }
        }
    }

    #[test]
    fn resolves_unit_enum_variants_to_typed_numeric_tags() {
        let source = r#"
enum State { Title, Playing, Paused }
var state: State = State.Playing
fn echo(value: State) -> State { return value }
var next_state: State = echo(State.Paused)
if state == State.Playing { Scratch.Looks.say("playing") }
"#;
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let opcodes = blocks
            .values()
            .map(|block| block["opcode"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(opcodes.contains(&"operator_equals"));
        assert!(opcodes.contains(&"procedures_definition"));
        assert!(opcodes.contains(&"data_setvariableto"));
        assert!(blocks.values().any(|block| {
            block["opcode"] == "data_setvariableto"
                && block["inputs"]["VALUE"] == json!([1, [4, "1"]])
        }));
        assert!(blocks.values().any(|block| {
            block["inputs"]
                .as_object()
                .is_some_and(|inputs| inputs.values().any(|input| *input == json!([1, [4, "2"]])))
        }));
    }

    #[test]
    fn lowers_match_expressions_with_value_and_returning_block_arms() {
        let source = r#"
enum State { Ready, Playing }
fn score(state: State) -> int {
    return match state {
        State.Ready => 0,
        State.Playing => {
            Scratch.Looks.say("playing")
            return 10
        },
    }
}
fn choose(state: State) -> int {
    match state {
        State.Ready => { return 0 },
        State.Playing => { return 10 },
    }
}
"#;
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let opcodes = blocks
            .values()
            .map(|block| block["opcode"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(opcodes.contains(&"control_if_else"));
        assert!(opcodes.contains(&"operator_equals"));
        assert!(opcodes.contains(&"procedures_definition"));
        assert!(opcodes.contains(&"looks_say"));
        assert!(opcodes.contains(&"data_setvariableto"));
    }

    #[test]
    fn lowers_match_statements_and_scalar_patterns() {
        let source = r#"
fn show(value: bool) {
    match value {
        true => Scratch.Looks.say("yes"),
        false => { Scratch.Looks.say("no") },
    }
}
var numeric: int = match 5 { 4 => 0, 5 => 1, _ => -1 }
var textual: text = match "yes" { "yes" => "matched", _ => "other" }
"#;
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        assert!(blocks.values().any(|block| block["opcode"] == "control_if_else"));
        assert_eq!(
            blocks
                .values()
                .filter(|block| block["opcode"] == "looks_say")
                .count(),
            2
        );
    }

    #[test]
    fn reports_match_type_exhaustiveness_and_block_errors() {
        for (source, expected) in [
            (
                "enum State { Ready, Done } fn f(state: State) -> int { return match state { State.Ready => 1, } }",
                "match is not exhaustive",
            ),
            (
                "enum State { Ready, Done } var state: State = State.Ready var value: int = match state { State.Ready => 1, State.Done => \"done\", }",
                "match arm type text does not match previous arm type int",
            ),
            (
                "enum State { Ready, Done } fn f(state: State) -> int { return match state { State.Ready => { Scratch.Looks.say(\"ready\") }, _ => 0, } }",
                "must end by returning",
            ),
        ] {
            let error = compile_source(source).unwrap_err();
            assert!(error.contains(expected), "expected {expected:?} in {error:?}");
        }
    }

    #[test]
    fn enum_tags_initialize_class_fields_and_namespaced_imports() {
        let source = r#"
ns Game { enum State { Ready, Done } }
use Game.State as State
class Controller {
    var state: State = State.Done
    fn is_done() -> bool { return self.state == State.Done }
}
var controller: Controller = Controller()
"#;
        let (project, _) = source_project(source);
        let variables = project["targets"][0]["variables"].as_object().unwrap();
        assert!(variables
            .values()
            .any(|variable| variable[0] == "controller_state" && variable[1] == 1));
    }

    #[test]
    fn rejects_invalid_enum_values_and_arithmetic() {
        for (source, expected) in [
            (
                "enum A { One, Two } enum B { One, Two } var value: A = A.One value = B.One",
                "cannot assign B to A variable",
            ),
            (
                "enum A { One, Two } var value: A = A.Missing",
                "enum \"A\" has no variant \"Missing\"",
            ),
            (
                "enum A { One, Two } var value: A = A.One + A.Two",
                "requires numeric operands",
            ),
            (
                "enum A { One, One }",
                "enum variant \"One\" is already declared",
            ),
        ] {
            let error = compile_source(source).unwrap_err();
            assert!(error.contains(expected), "expected {expected:?} in {error:?}");
        }
    }

    #[test]
    fn warp_functions_disable_screen_refresh_on_custom_blocks() {
        let (project, _) = source_project("warp fn fast() {}\nfn normal() {}");
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let warp_values: Vec<_> = blocks
            .values()
            .filter(|block| block["opcode"] == "procedures_definition")
            .map(|definition| {
                let prototype = definition["inputs"]["custom_block"][1]
                    .as_str()
                    .unwrap();
                (
                    blocks[prototype]["mutation"]["proccode"]
                        .as_str()
                        .unwrap()
                        .to_string(),
                    blocks[prototype]["mutation"]["warp"]
                        .as_str()
                        .unwrap()
                        .to_string(),
                )
            })
            .collect();
        assert_eq!(warp_values.len(), 2);
        assert!(warp_values.contains(&("fast".to_string(), "true".to_string())));
        assert!(warp_values.contains(&("normal".to_string(), "false".to_string())));
    }

    #[test]
    fn emits_independent_scratch_event_scripts() {
        let source = r#"
use Scratch.Events as Events
event Events.greenFlag {
    Scratch.Looks.say("start")
    send reset
}
event Events.keyPressed("space") {
    Scratch.Looks.say("space")
}
event Events.keyPressed("space") {
    Scratch.Looks.say("space again")
}
event reset {
    Scratch.Looks.say("reset")
}
event reset {
    Scratch.Looks.say("reset again")
}
event Events.backdropSwitchedTo("backdrop1") {
    Scratch.Looks.say("backdrop")
}
event Events.spriteClicked {}
event Events.cloneStart {}
"#;
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let hats: Vec<_> = blocks
            .values()
            .filter(|block| block["topLevel"] == true)
            .collect();
        assert_eq!(hats.len(), 8);

        let by_opcode = |opcode: &str| {
            hats.iter()
                .find(|block| block["opcode"] == opcode)
                .copied()
                .unwrap_or_else(|| panic!("missing event hat {opcode}"))
        };
        let green_flag = by_opcode("event_whenflagclicked");
        assert!(!green_flag["next"].is_null());
        let key = by_opcode("event_whenkeypressed");
        assert_eq!(key["fields"]["KEY_OPTION"][0], "space");
        assert!(!key["next"].is_null());
        assert_eq!(
            hats.iter()
                .filter(|block| block["opcode"] == "event_whenkeypressed")
                .count(),
            2
        );
        let broadcast_hats = hats
            .iter()
            .filter(|block| block["opcode"] == "event_whenbroadcastreceived")
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(broadcast_hats.len(), 2);
        assert!(broadcast_hats
            .iter()
            .all(|block| block["fields"]["BROADCAST_OPTION"][0] == "reset"));
        let broadcast_id = project["targets"][0]["broadcasts"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, value)| *value == "reset")
            .unwrap()
            .0;
        assert!(broadcast_hats.iter().all(|block| {
            block["fields"]["BROADCAST_OPTION"][1].as_str() == Some(broadcast_id.as_str())
        }));
        let send = blocks
            .values()
            .find(|block| block["opcode"] == "event_broadcast")
            .expect("message send block");
        let menu_id = send["inputs"]["BROADCAST_INPUT"][1].as_str().unwrap();
        assert_eq!(blocks[menu_id]["fields"]["BROADCAST_OPTION"][0], "reset");
        assert_eq!(
            blocks[menu_id]["fields"]["BROADCAST_OPTION"][1].as_str(),
            Some(broadcast_id.as_str())
        );
        let backdrop = by_opcode("event_whenbackdropswitchesto");
        assert_eq!(backdrop["fields"]["BACKDROP"][0], "backdrop1");
        by_opcode("event_whenthisspriteclicked");
        by_opcode("control_start_as_clone");

        let mut y_coordinates: Vec<_> = hats
            .iter()
            .map(|block| block["y"].as_i64().unwrap())
            .collect();
        y_coordinates.sort_unstable();
        y_coordinates.dedup();
        assert_eq!(y_coordinates.len(), hats.len());
    }

    #[test]
    fn merges_module_runtime_statements_into_single_explicit_green_flag() {
        let (project, _) = source_project(
            "use Scratch.Events.greenFlag\nvar score: int = 0\nevent greenFlag { score += 1 }",
        );
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let hats: Vec<_> = blocks
            .values()
            .filter(|block| block["topLevel"] == true)
            .collect();
        assert_eq!(hats.len(), 1);
        assert_eq!(hats[0]["opcode"], "event_whenflagclicked");
        let first = hats[0]["next"].as_str().unwrap();
        assert_eq!(blocks[first]["opcode"], "data_setvariableto");
        let second = blocks[first]["next"].as_str().unwrap();
        assert_eq!(blocks[second]["opcode"], "data_setvariableto");
        assert!(compile_source(
            "use Scratch.Events.greenFlag\nvar score: int = 0\nevent greenFlag {}\nevent greenFlag {}"
        )
        .unwrap_err()
        .contains("multiple greenFlag handlers"));
    }

    #[test]
    fn validates_builtin_event_selectors_and_custom_message_syntax() {
        assert!(compile_source("event unknown() {}")
            .unwrap_err()
            .contains("unknown Scratch event"));
        assert!(compile_source("use Scratch.Events.greenFlag\nevent greenFlag() {}")
            .unwrap_err()
            .contains("takes no arguments or parentheses"));
        assert!(compile_source("use Scratch.Events as E\nevent E.keyPressed(1) {}")
            .unwrap_err()
            .contains("value must be a string literal"));
        assert!(compile_source("event first() {}")
            .unwrap_err()
            .contains("unknown Scratch event"));
        assert!(compile_source("event greenFlag() main {}")
            .unwrap_err()
            .contains("expected \"{\""));
        assert!(compile_source("ns Game { event start {} }")
            .unwrap_err()
            .contains("must be declared at module scope"));
    }

    #[test]
    fn imports_builtin_events_by_namespace_member_and_alias() {
        source_project(
            "use Scratch.Events as Events\nevent Events.greenFlag {}\nuse Scratch.Events.keyPressed as key\nevent key(\"space\") {}\nuse Scratch.Events.{spriteClicked, cloneStart}\nevent spriteClicked {}\nevent cloneStart {}",
        );
        source_project("event Scratch.Events.backdropSwitchedTo(\"backdrop1\") {}");
        let (project, _) = source_project(
            "use Scratch.Events.greenFlag\nevent greenFlag {}\nevent greenFlag {}",
        );
        let green_flags = project["targets"][1]["blocks"]
            .as_object()
            .unwrap()
            .values()
            .filter(|block| block["opcode"] == "event_whenflagclicked")
            .count();
        assert_eq!(green_flags, 2);
    }

    #[test]
    fn compiles_the_documented_event_example() {
        source_project(include_str!("../../examples/events.rk"));
    }

    #[test]
    fn compiles_the_match_example() {
        source_project(include_str!("../../examples/match.rk"));
    }

    #[test]
    fn rejects_const_assignment_and_non_boolean_conditions() {
        assert!(
            compile_source("const score: int = 0\nscore = 1")
                .unwrap_err()
                .contains("cannot assign to const")
        );
        assert!(
            compile_source("var score: int = 0\nif score { score = 1 }")
                .unwrap_err()
                .contains("if condition must have type bool")
        );
    }

    #[test]
    fn rejects_unknown_names_and_resolves_shadowed_bindings() {
        assert!(
            compile_source("var score = missing + 1")
                .unwrap_err()
                .contains("unknown variable \"missing\"")
        );
        let (project, _) = source_project(
            "var value: int = 1\nif true { var value: int = 2\nvalue = value + 1 }\nvalue = value + 1",
        );
        let project_variables = project["targets"][0]["variables"].as_object().unwrap();
        let project_names: Vec<&str> = project_variables
            .values()
            .map(|entry| entry[0].as_str().unwrap())
            .collect();
        let target_variables = project["targets"][1]["variables"].as_object().unwrap();
        let target_names: Vec<&str> = target_variables
            .values()
            .map(|entry| entry[0].as_str().unwrap())
            .collect();
        assert!(project_names.contains(&"value"));
        assert!(target_names.contains(&"value_2"));
    }

    #[test]
    fn namespaces_imports_and_scratch_rotation_blocks_are_lowered() {
        let (project, _) = source_project(
            "use Scratch.Motion as motion\nuse Scratch.Motion.{move, rotate}\nns Gameplay { fn turn_and_move(steps: int) { move(steps)\nrotate(15)\nmotion.rotateCW(30)\nScratch.Motion.rotateCCW(45) } }\nGameplay.turn_and_move(10)",
        );
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let opcodes: Vec<&str> = blocks
            .values()
            .map(|block| block["opcode"].as_str().unwrap())
            .collect();
        assert!(opcodes.contains(&"motion_movesteps"));
        assert_eq!(
            opcodes
                .iter()
                .filter(|opcode| **opcode == "motion_turnright")
                .count(),
            2
        );
        assert!(opcodes.contains(&"motion_turnleft"));
        assert!(opcodes.contains(&"procedures_definition"));
        assert!(opcodes.contains(&"procedures_call"));

        let (aliased_project, _) =
            source_project("use Scratch.Motion.rotateCW as clockwise\nclockwise(90)");
        let aliased_blocks = aliased_project["targets"][1]["blocks"].as_object().unwrap();
        assert!(
            aliased_blocks
                .values()
                .any(|block| block["opcode"] == "motion_turnright")
        );

        let (group_alias_project, _) =
            source_project("use Scratch.Motion as motion.{rotate}\nmotion.rotate(45)");
        let group_alias_blocks = group_alias_project["targets"][1]["blocks"]
            .as_object()
            .unwrap();
        assert!(
            group_alias_blocks
                .values()
                .any(|block| block["opcode"] == "motion_turnright")
        );
    }

    #[test]
    fn scratch_lists_generate_native_list_metadata_and_blocks() {
        let source = format!(
            "{}\ninventory.clear()",
            include_str!("../../examples/scratch_lists.rk")
        );
        let (project, _) = source_project(&source);
        let lists = project["targets"][0]["lists"].as_object().unwrap();
        assert_eq!(lists.len(), 1);
        let (list_id, list_data) = lists.iter().next().unwrap();
        assert_eq!(list_data[0], "inventory");
        assert_eq!(list_data[1], json!([]));
        assert_eq!(list_data.as_array().unwrap().len(), 2);

        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let mut opcodes = Vec::new();
        for block in blocks.values() {
            let opcode = block["opcode"].as_str().unwrap();
            if matches!(
                opcode,
                "data_addtolist"
                    | "data_insertatlist"
                    | "data_replaceitemoflist"
                    | "data_itemoflist"
                    | "data_lengthoflist"
                    | "data_listcontainsitem"
                    | "data_itemnumoflist"
                    | "data_deleteoflist"
                    | "data_deletealloflist"
                    | "data_showlist"
                    | "data_hidelist"
            ) {
                opcodes.push(opcode);
                assert_eq!(block["fields"]["LIST"][0], "inventory");
                assert_eq!(block["fields"]["LIST"][1], *list_id);
            }
        }
        for opcode in [
            "data_addtolist",
            "data_insertatlist",
            "data_replaceitemoflist",
            "data_itemoflist",
            "data_lengthoflist",
            "data_listcontainsitem",
            "data_itemnumoflist",
            "data_deleteoflist",
            "data_deletealloflist",
            "data_showlist",
            "data_hidelist",
        ] {
            assert!(opcodes.contains(&opcode), "missing opcode {opcode}");
        }
    }

    #[test]
    fn scratch_list_handles_are_static_and_generics_value_is_a_scratch_type() {
        let source = "use Scratch.Generics.List as SList\nuse Scratch.Generics.Value as SValue\nvar items: SList = SList.new()\nfn first() -> SValue { return items.get(1) }\nvar value: SValue = first()";
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        assert!(
            blocks
                .values()
                .any(|block| block["opcode"] == "data_itemoflist")
        );
        assert!(
            blocks
                .values()
                .any(|block| block["opcode"] == "procedures_definition")
        );

        assert!(
            compile_source(
                "use Scratch.Generics.List as SList\nfn local() { var items: SList = SList.new() }"
            )
            .unwrap_err()
            .contains("module-scope")
        );
        assert!(
            compile_source("use Scratch.Generics.List as SList\nvar items: SList = SList.new()\nvar alias: SList = items")
                .unwrap_err()
                .contains("can only be created with Scratch.Generics.List.new()")
        );
        assert!(
            compile_source("use Scratch.Generics.List as SList\nfn takes(items: SList) {}")
                .unwrap_err()
                .contains("cannot be function parameters")
        );
        assert!(compile_source("scratch list items").is_err());
    }

    #[test]
    fn scratch_list_namespace_imports_validate_and_lower() {
        let (project, _) = source_project(
            "use Scratch.Generics.List as lists\nuse Scratch.Generics.Value as Value\nvar values: lists = lists.new()\nvar item: Value = values.get(1)\nvalues.set(1, item)",
        );
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let opcodes: Vec<&str> = blocks
            .values()
            .map(|block| block["opcode"].as_str().unwrap())
            .collect();
        assert!(opcodes.contains(&"data_itemoflist"));
        assert!(opcodes.contains(&"data_replaceitemoflist"));
    }

    #[test]
    fn class_methods_private_members_and_self_returning_new_compile() {
        let source = r#"
class Counter {
    public var value: int = 0
    private var secret: int = 1

    fn new() {
        self.secret = 2
        return self
    }

    public fn increase(amount: int) {
        self.value += amount
        self.hidden()
    }

    public fn getValue() -> int {
        return self.value
    }

    private warp fn hidden() {
        self.secret += 1
    }
}

var counter: Counter = Counter.new()
counter.increase(3)
var result: int = counter.getValue()
"#;
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let definitions = blocks
            .values()
            .filter(|block| block["opcode"] == "procedures_definition")
            .collect::<Vec<_>>();
        assert_eq!(definitions.len(), 4);
        let proccodes = definitions
            .iter()
            .map(|definition| {
                let prototype = definition["inputs"]["custom_block"][1]
                    .as_str()
                    .unwrap();
                blocks[prototype]["mutation"]["proccode"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(proccodes.len(), 4);
        assert!(
            blocks
                .values()
                .any(|block| block["opcode"] == "procedures_call")
        );
    }

    #[test]
    fn private_class_members_are_rejected_outside_the_class() {
        let source = "class Secret { private var value: int = 0 private fn hide() {} }\nvar secret = Secret()\nsecret.value = 1";
        assert!(compile_source(source).unwrap_err().contains("field \"value\" is private"));

        let source = "class Secret { private var value: int = 0 }\nvar secret = Secret()\nvar outside = secret.value";
        assert!(compile_source(source).unwrap_err().contains("field \"value\" is private"));

        let source = "class Secret { private fn hide() {} }\nvar secret = Secret()\nsecret.hide()";
        assert!(compile_source(source).unwrap_err().contains("method \"hide\" is private"));
    }

    #[test]
    fn class_instance_annotations_resolve_and_methods_are_specialized_per_instance() {
        let source = "class Value { var count: int = 0 fn new() { return self } fn add() { self.count += 1 } }\nvar first: Value = Value.new()\nvar second: Value = Value.new()\nfirst.add()\nsecond.add()";
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let proccodes = blocks
            .values()
            .filter(|block| block["opcode"] == "procedures_definition")
            .map(|definition| {
                let prototype = definition["inputs"]["custom_block"][1]
                    .as_str()
                    .unwrap();
                blocks[prototype]["mutation"]["proccode"]
                    .as_str()
                    .unwrap()
            })
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(proccodes.len(), 4);
    }

    #[test]
    fn generated_field_names_avoid_later_list_resource_names() {
        let source = "use Scratch.Generics.List as SList\nclass Entry { var score: int = 0 fn new() { return self } }\nvar entry: Entry = Entry.new()\nvar entry_score: SList = SList.new()";
        let (project, _) = source_project(source);
        let target = &project["targets"][0];
        assert!(target["lists"].as_object().unwrap().values().any(|list| list[0] == "entry_score"));
        assert!(target["variables"].as_object().unwrap().values().any(|variable| variable[0] == "entry_score_2"));
    }

    #[test]
    fn specialized_method_custom_block_names_avoid_user_function_names() {
        let source = "fn __rake_method_0_0_0_1() {}\nclass Entry { fn new() { return self } fn work() {} }\nvar entry: Entry = Entry.new()";
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let proccodes = blocks
            .values()
            .filter(|block| block["opcode"] == "procedures_definition")
            .map(|definition| {
                let prototype = definition["inputs"]["custom_block"][1]
                    .as_str()
                    .unwrap();
                blocks[prototype]["mutation"]["proccode"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(proccodes.len(), 3);
        assert!(proccodes.contains("__rake_method_0_0_0_1"));
        assert!(proccodes.contains("__rake_method_0_0_0_2"));
    }

    #[test]
    fn namespaced_classes_support_typed_instances_and_methods() {
        let source = "ns Model { class Counter { fn new() { return self } fn increment() {} } }\nvar counter: Model.Counter = Model.Counter.new()\ncounter.increment()";
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        assert_eq!(
            blocks
                .values()
                .filter(|block| block["opcode"] == "procedures_definition")
                .count(),
            2
        );
    }

    #[test]
    fn renders_source_spanned_errors_with_ariadne() {
        let source = "// 東京\nvar score: int = 0\nif score { score = 1 }";
        let error = compile_source(source).unwrap_err();
        let rendered = render_diagnostic("example.src", source, &error);
        assert!(rendered.contains("example.src"));
        assert!(rendered.contains("example.src:3:4"));
        assert!(rendered.contains("if condition must have type bool"));
    }

    #[test]
    fn writes_project_json_and_assets_into_sb3_archive() {
        let (project, assets) = source_project("var value: int = 3");
        let path = std::env::temp_dir().join(format!("rake-test-{}.sb3", std::process::id()));
        write_sb3(&path, &project, &assets).expect("write archive");
        let file = File::open(&path).expect("open archive");
        let mut archive = ZipArchive::new(file).expect("read zip");
        let mut text = String::new();
        archive
            .by_name("project.json")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["meta"]["agent"], "Rake compiler");
        assert_eq!(archive.len(), assets.len() + 1);
        drop(archive);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn emits_typed_lowered_ir_and_raw_project_json() {
        let compilation = compile_source_with_ir("var value: int = 3\nvalue += 1")
            .expect("compile source with IR");
        assert!(
            compilation
                .ir
                .starts_with("Rake IR (typed syntax tree after function-call lowering)")
        );
        assert!(compilation.ir.contains("VarDecl"));
        assert!(compilation.ir.contains("Assign"));

        let path = std::env::temp_dir().join(format!("rake-json-test-{}.json", std::process::id()));
        write_project_json(&path, &compilation.project).expect("write project JSON");
        let text = fs::read_to_string(&path).expect("read project JSON");
        let saved: Value = serde_json::from_str(&text).expect("parse project JSON");
        assert_eq!(saved, compilation.project);
        assert!(
            text.contains("\n  \"targets\""),
            "JSON should be pretty-printed"
        );
        fs::remove_file(path).unwrap();
    }

    fn opcodes(project: &Value) -> Vec<String> {
        project["targets"][1]["blocks"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|block| block["opcode"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn modulo_compound_assignments_and_increments_compile() {
        let source = "var n: int = 10\nvar f: float = 1.5\nvar r: int = n % 3\nn *= 2\nn %= 4\nn++\nn--\nf /= 2\nf -= 0.5";
        let (project, _) = source_project(source);
        let opcodes = opcodes(&project);
        for opcode in [
            "operator_mod",
            "operator_multiply",
            "operator_add",
            "operator_subtract",
            "operator_divide",
        ] {
            assert!(opcodes.iter().any(|op| op == opcode), "missing opcode {opcode}");
        }

        let class_source = "class Counter { var count: int = 0 fn new() { return self } fn tick() { self.count++ } }\nvar counter: Counter = Counter.new()\ncounter.count *= 3\ncounter.count--";
        compile_source(class_source).expect("field compound assignments compile");
    }

    #[test]
    fn compound_assignments_keep_static_types() {
        let error = compile_source("var n: int = 10\nn /= 2").unwrap_err();
        assert!(error.contains("cannot assign float to int variable"), "{error}");
        let error = compile_source("var n: int = 1\nn %= 1.5").unwrap_err();
        assert!(error.contains("cannot assign float to int variable"), "{error}");
        let error = compile_source("var ok: bool = true\nok++").unwrap_err();
        assert!(error.contains("requires numeric operands"), "{error}");
        let error = compile_source("const n: int = 1\nn++").unwrap_err();
        assert!(error.contains("cannot assign to const"), "{error}");
        let error = compile_source("var s: text = \"a\"\ns -= \"b\"").unwrap_err();
        assert!(error.contains("requires numeric operands"), "{error}");
    }

    #[test]
    fn text_plus_joins_and_requires_text_operands() {
        let (project, _) = source_project(
            "var name: text = \"Rake\"\nvar message: text = \"Hi \" + name\nmessage += \"!\"",
        );
        let opcodes = opcodes(&project);
        assert_eq!(opcodes.iter().filter(|op| *op == "operator_join").count(), 2);
        assert!(!opcodes.iter().any(|op| op == "operator_add"));

        let error = compile_source("var message: text = \"Score: \" + 3").unwrap_err();
        assert!(error.contains("text(...)"), "{error}");
        compile_source("var score: int = 3\nvar message: text = \"Score: \" + text(score)")
            .expect("explicit text conversion joins");
    }

    #[test]
    fn conversion_functions_type_check_and_emit_scratch_blocks() {
        let source = r#"
var f: float = 3.7
var t: text = "42"
var flag: bool = true
var a: int = int(f)
var b: int = int(t)
var c: float = float(t)
var d: text = text(a)
var e: bool = bool(a)
var g: int = int(flag)
var h: float = float(a)
"#;
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let floors = blocks
            .values()
            .filter(|block| {
                block["opcode"] == "operator_mathop" && block["fields"]["OPERATOR"][0] == "floor"
            })
            .count();
        assert_eq!(floors, 3, "int(float), int(text), int(bool) use floor");
        let opcodes = opcodes(&project);
        for opcode in ["operator_add", "operator_join", "operator_not", "operator_equals"] {
            assert!(opcodes.iter().any(|op| op == opcode), "missing opcode {opcode}");
        }

        for (bad, message) in [
            ("var x: bool = bool(\"yes\")", "cannot convert text to bool"),
            ("var x: int = int(1, 2)", "takes exactly 1 argument"),
            (
                "use Scratch.Generics.List as SList\nvar items: SList = SList.new()\nvar n: int = int(items)",
                "cannot convert",
            ),
        ] {
            let error = compile_source(bad).unwrap_err();
            assert!(error.contains(message), "{bad}: {error}");
        }
    }

    #[test]
    fn compiles_the_hex_conversion_program_with_operators() {
        let source = r#"
fn convertToHex(_value: int) -> text {
    var value: int = _value
    const hex_chars: text = "0123456789ABCDEF"
    var result = ""
    var is_negative = false
    if value == 0 { return "0" }
    if value < 0 {
        is_negative = true
        value = -value
    }
    while value > 0 {
        var remainder = value % 16
        result = hex_chars[remainder] + result
        value = int(value / 16)
    }
    if is_negative { return "-" + result }
    return result
}

event Scratch.Events.greenFlag {
    while true {
        Scratch.Sensing.askAndWait("Enter decimal value:")
        var value = int(Scratch.Sensing.answer())
        Scratch.Looks.sayForSeconds(convertToHex(value), 5)
    }
}
"#;
        let (project, _) = source_project(source);
        let opcodes = opcodes(&project);
        for opcode in ["operator_mod", "operator_join", "operator_mathop", "operator_letter_of"] {
            assert!(opcodes.iter().any(|op| op == opcode), "missing opcode {opcode}");
        }
    }

    #[test]
    fn text_indexing_is_zero_based_letter_of() {
        let source = "var word: text = \"Rake\"\nvar i: int = 2\nvar first: text = word[0]\nvar third: text = word[i]\nvar lit: text = \"abc\"[1]";
        let (project, _) = source_project(source);
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let letters = blocks
            .values()
            .filter(|block| block["opcode"] == "operator_letter_of")
            .collect::<Vec<_>>();
        assert_eq!(letters.len(), 3);
        // Literal indexes are shifted at compile time; others add 1 in Scratch.
        let literal_letters = letters
            .iter()
            .filter_map(|block| block["inputs"]["LETTER"][1][1].as_str())
            .collect::<Vec<_>>();
        assert!(literal_letters.contains(&"1") && literal_letters.contains(&"2"), "{literal_letters:?}");
        let dynamic = letters
            .iter()
            .find(|block| block["inputs"]["LETTER"][0] == 3)
            .expect("variable index uses a reporter");
        let add = &blocks[dynamic["inputs"]["LETTER"][1].as_str().unwrap()];
        assert_eq!(add["opcode"], "operator_add");
        assert_eq!(add["inputs"]["NUM2"], json!([1, [4, "1"]]));

        for (bad, message) in [
            ("var n: int = 5\nvar x: text = n[0]", "cannot index int"),
            ("var s: text = \"ab\"\nvar x: text = s[0.5]", "text index must be int"),
            ("var s: text = \"ab\"\nvar x: text = s[\"0\"]", "text index must be int"),
            ("var s: text = \"ab\"\ns[0] = \"c\"", "cannot be assigned"),
        ] {
            let error = compile_source(bad).unwrap_err();
            assert!(error.contains(message), "{bad}: {error}");
        }
    }
}

#[cfg(test)]
mod array_tests {
    use super::*;

    fn project(source: &str) -> Value {
        compile_source(source).expect("compile source").0
    }

    fn sprite_blocks(project: &Value) -> Vec<Value> {
        project["targets"][1]["blocks"].as_object().unwrap().values().cloned().collect()
    }

    fn blocks_with(project: &Value, opcode: &str) -> Vec<Value> {
        sprite_blocks(project).into_iter().filter(|block| block["opcode"] == opcode).collect()
    }

    fn list_names(project: &Value, target: usize) -> Vec<String> {
        project["targets"][target]["lists"]
            .as_object()
            .unwrap()
            .values()
            .map(|list| list[0].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn module_arrays_are_stage_lists_and_local_arrays_are_sprite_lists() {
        let project = project(
            "var scores: Array<int> = [1, 2]\nfn f() { var local: Array<text> = [\"a\"]\nlocal.push(\"b\") }\nf()",
        );
        assert_eq!(list_names(&project, 0), vec!["scores"]);
        assert_eq!(list_names(&project, 1), vec!["local"]);
        assert!(project["targets"][0]["variables"].as_object().unwrap().is_empty());
        // Declarations clear the list and push each literal item at run time.
        assert_eq!(blocks_with(&project, "data_deletealloflist").len(), 2);
        assert_eq!(blocks_with(&project, "data_addtolist").len(), 4);
    }

    #[test]
    fn indices_are_zero_based_and_shifted_for_scratch() {
        let project = project(
            "var xs: Array<int> = [5, 6]\nvar i: int = 0\nvar a: int = xs[1]\nvar b: int = xs[i]\nxs[0] = 7\nxs.insert(0, 1)\nxs.removeAt(1)",
        );
        let item = &blocks_with(&project, "data_itemoflist");
        assert!(item.iter().any(|block| block["inputs"]["INDEX"] == json!([1, [7, "2"]])));
        // A variable index becomes `i + 1`.
        assert!(item.iter().any(|block| block["inputs"]["INDEX"][0] == json!(3)));
        assert_eq!(blocks_with(&project, "data_replaceitemoflist")[0]["inputs"]["INDEX"], json!([1, [7, "1"]]));
        assert_eq!(blocks_with(&project, "data_insertatlist")[0]["inputs"]["INDEX"], json!([1, [7, "1"]]));
        assert_eq!(blocks_with(&project, "data_deleteoflist")[0]["inputs"]["INDEX"], json!([1, [7, "2"]]));
    }

    #[test]
    fn index_of_returns_zero_based_or_minus_one() {
        let project = project("var xs: Array<text> = [\"a\"]\nvar at: int = xs.indexOf(\"a\")\nvar n: int = xs.length()\nvar has: bool = xs.contains(\"a\")");
        let subtract = blocks_with(&project, "operator_subtract");
        assert_eq!(subtract.len(), 1);
        assert_eq!(subtract[0]["inputs"]["NUM2"], json!([1, [4, "1"]]));
        assert_eq!(blocks_with(&project, "data_itemnumoflist").len(), 1);
        assert_eq!(blocks_with(&project, "data_lengthoflist").len(), 1);
        assert_eq!(blocks_with(&project, "data_listcontainsitem").len(), 1);
    }

    #[test]
    fn assignment_copies_items_and_self_reads_use_a_temporary_list() {
        let project = project(
            "var xs: Array<int> = [1, 2]\nvar ys: Array<int> = xs\nxs = [xs[1], xs[0]]\nys = ys",
        );
        // ys = xs and the swap's temporary copy each loop over the source list.
        assert_eq!(blocks_with(&project, "control_repeat").len(), 2);
        assert!(list_names(&project, 1).iter().any(|name| name.starts_with("__rake_array_")));
        let copy = &blocks_with(&project, "control_repeat")[0];
        assert!(copy["inputs"]["SUBSTACK"][1].is_string());
    }

    #[test]
    fn empty_literals_take_the_declared_type_and_ints_widen_to_floats() {
        project("var xs: Array<float> = []\nxs = [1, 2.5]\nvar ys = [1, 2.5]\nxs = ys\nvar vs: Array<Scratch.Generics.Value> = [1, \"a\", true]");
    }

    #[test]
    fn bool_items_compare_like_bool_variables() {
        let project = project("var flags: Array<bool> = [true]\nif flags[0] { Scratch.Looks.say(\"on\") }");
        let item = &blocks_with(&project, "data_itemoflist")[0];
        let parent = item["parent"].as_str().unwrap();
        assert_eq!(project["targets"][1]["blocks"][parent]["opcode"], "operator_equals");
    }

    #[test]
    fn statements_after_multi_block_array_steps_stay_connected() {
        let project = project("var xs: Array<int> = [1]\nvar ys: Array<int> = xs\nScratch.Looks.say(\"done\")");
        let say = &blocks_with(&project, "looks_say")[0];
        let previous = say["parent"].as_str().unwrap();
        assert_eq!(project["targets"][1]["blocks"][previous]["opcode"], "control_repeat");
    }

    #[test]
    fn rejects_invalid_array_uses() {
        for (bad, message) in [
            ("var xs = []", "cannot infer the item type of an empty array"),
            ("var xs: Array<int> = [1, \"a\"]", "array item has type text"),
            ("var xs: Array<int> = [1]\nvar t: text = xs[0]", "cannot initialize text"),
            ("var xs: Array<int> = [1]\nvar v = xs[\"0\"]", "array index must be int"),
            ("var xs: Array<int> = [1]\nvar v = xs[-1]", "negative indices are not supported"),
            ("const xs: Array<int> = [1]\nxs.push(2)", "cannot modify const array"),
            ("const xs: Array<int> = [1]\nxs[0] = 2", "cannot modify const array"),
            ("var xs: Array<int> = [1]\nxs.length()", "must be used as an expression"),
            ("var xs: Array<int> = [1]\nvar n = xs.push(1)", "does not return a value"),
            ("var xs: Array<int> = [1]\nxs.append(1)", "has no method \"append\""),
            ("var xs: Array<int> = [1]\nxs.push(\"a\")", "cannot pass text to push()"),
            ("var xs: Array<int> = [1]\nvar ys: Array<text> = xs", "cannot initialize Array<text> with Array<int>"),
            ("var xs: Array<int> = [1]\nvar b = xs == xs", "arrays cannot be compared"),
            ("var xs: Array<int> = [1]\nxs += [2]", "arrays support only `=` assignment"),
            ("var xs: Array<int> = [1]\nScratch.Looks.say(xs)", "cannot pass Array<int>"),
            ("fn f(xs: Array<int>) {}", "array parameters are not supported yet"),
            ("fn f() -> Array<int> { return [1] }", "functions cannot return arrays yet"),
            ("class C { var xs: Array<int> = [1] }", "array class fields are not supported yet"),
            ("var xs: Array<Array<int>> = []", "array elements must be"),
            ("var word: text = \"ab\"\nword[0] = \"c\"", "text characters cannot be assigned"),
        ] {
            let error = compile_source(bad).unwrap_err();
            assert!(error.contains(message), "{bad}: {error}");
        }
    }

    #[test]
    fn compiles_the_array_example() {
        compile_source(include_str!("../../examples/arrays.rk")).expect("examples/arrays.rk compiles");
    }
}

#[cfg(test)]
mod text_runtime_tests {
    use super::*;

    fn project(source: &str) -> Value {
        compile_source(source).expect("compile source").0
    }

    fn costume_names(project: &Value) -> Vec<String> {
        project["targets"][1]["costumes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|costume| costume["name"].as_str().unwrap().to_string())
            .collect()
    }

    fn proccodes(project: &Value) -> Vec<String> {
        let mut codes: Vec<String> = project["targets"][1]["blocks"]
            .as_object()
            .unwrap()
            .values()
            .filter(|block| block["opcode"] == "procedures_prototype")
            .map(|block| block["mutation"]["proccode"].as_str().unwrap().to_string())
            .collect();
        codes.sort();
        codes
    }

    #[test]
    fn text_functions_load_the_runtime_and_keep_only_used_functions() {
        let project = project("var code: int = Text.codeAt(\"a\", 0)");
        assert_eq!(proccodes(&project), vec!["Text.codeAt %s %n", "Text.isUpper %s"]);
        // The ASCII table is written into the project instead of being built at run time.
        let lists = project["targets"][0]["lists"].as_object().unwrap();
        let table = lists.values().find(|list| list[0] == "__rake_lib_text_ascii").unwrap();
        assert_eq!(table[1].as_array().unwrap().len(), 95);
        assert_eq!(table[1][0], " ");
        assert_eq!(table[1][94], "~");
        // Locals of pruned functions such as toLower do not become variables.
        let variables = project["targets"][1]["variables"].as_object().unwrap();
        assert!(!variables.values().any(|entry| entry[0] == "__rake_lib_text_result"));
        // Every runtime function is a warp custom block.
        assert!(project["targets"][1]["blocks"]
            .as_object()
            .unwrap()
            .values()
            .filter(|block| block["opcode"] == "procedures_prototype")
            .all(|block| block["mutation"]["warp"] == "true"));
    }

    #[test]
    fn case_reading_functions_add_helper_costumes() {
        let with_case = project("var same: bool = Text.equalsExact(\"a\", \"A\")");
        let names = costume_names(&with_case);
        assert_eq!(names[0], "costume1");
        assert_eq!(names[1], "__rake_text_base");
        assert_eq!(names.len(), 28);
        assert!(names.contains(&"Z".to_string()));

        let without_case = project("var loud: text = Text.toUpper(\"a\") + Text.fromCode(65)");
        assert_eq!(costume_names(&without_case), vec!["costume1"]);
        assert!(!proccodes(&without_case).iter().any(|code| code.starts_with("Text.isUpper")));
    }

    #[test]
    fn programs_without_text_or_with_their_own_text_namespace_do_not_load_it() {
        let plain = project("var n: int = 1");
        assert!(plain["targets"][0]["lists"].as_object().unwrap().is_empty());
        let own = project("ns Text { fn codeAt(value: text, index: int) -> int { return 7 } }\nvar n: int = Text.codeAt(\"a\", 0)");
        assert_eq!(proccodes(&own), vec!["Text.codeAt %s %n"]);
        assert!(own["targets"][0]["lists"].as_object().unwrap().is_empty());
    }

    #[test]
    fn module_const_literal_arrays_are_prefilled_without_runtime_blocks() {
        let project = project("enum E { A, B }\nconst xs: Array<int> = [1, -2]\nconst flags: Array<bool> = [true]\nconst es: Array<E> = [E.B]\nvar v: int = xs[0]");
        let lists = project["targets"][0]["lists"].as_object().unwrap();
        let contents = |name: &str| lists.values().find(|list| list[0] == name).unwrap()[1].clone();
        assert_eq!(contents("xs"), json!([1, -2]));
        assert_eq!(contents("flags"), json!([true]));
        assert_eq!(contents("es"), json!([1]));
        let opcodes: Vec<&str> = project["targets"][1]["blocks"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|block| block["opcode"].as_str())
            .collect();
        assert!(!opcodes.contains(&"data_addtolist") && !opcodes.contains(&"data_deletealloflist"));
        // `var` arrays and non-literal items are still set up at run time.
        let runtime = super::array_tests_support::opcodes("var n: int = 1\nconst ys: Array<int> = [n]");
        assert!(runtime.contains(&"data_addtolist".to_string()));
    }

    #[test]
    fn string_literals_that_look_like_delimiters_parse_as_values() {
        project("Scratch.Looks.say(\")\")\nconst xs: Array<text> = [\"]\", \",\"]");
        project("macro! show(value) { Scratch.Looks.say(value) }\nshow!(\",\")");
    }

    #[test]
    fn rejects_user_costumes_that_break_case_detection() {
        assert!(check_text_costume_names(&[json!({"name": "a"})]).unwrap_err().contains("\"a\""));
        assert!(check_text_costume_names(&[json!({"name": "A"}), json!({"name": "idle"})]).is_ok());
        // An existing uppercase costume serves as its own helper.
        let (helpers, _) = text_helper_costumes(&[json!({"name": "A"})]);
        assert_eq!(helpers.len(), 26);
    }

    #[test]
    fn compiles_the_text_example() {
        compile_source(include_str!("../../examples/text.rk")).expect("examples/text.rk compiles");
    }
}

#[cfg(test)]
mod array_tests_support {
    use super::*;

    pub(super) fn opcodes(source: &str) -> Vec<String> {
        compile_source(source).expect("compile source").0["targets"][1]["blocks"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|block| block["opcode"].as_str().map(str::to_string))
            .collect()
    }
}

#[cfg(test)]
mod sprite_variable_tests {
    use super::*;

    fn has(target: &Value, kind: &str, name: &str) -> bool {
        target[kind].as_object().unwrap().values().any(|entry| entry[0] == name)
    }

    #[test]
    fn sprite_declarations_are_stored_on_the_sprite() {
        let source = "use Scratch.Generics.List as SList
class Point { public var x: int = 3 }
var score: int = 0
sprite var hp: int = 10
sprite const names: Array<text> = [\"a\", \"b\"]
sprite var bag: SList = SList.new()
sprite var origin: Point = Point()
fn hit() { hp -= 1 }
hit()
bag.add(names[0])
origin.x += 1
var sprite: int = 1
sprite = sprite + hp";
        let (project, _, _) = compile_source(source).expect("sprite declarations should compile");
        let (stage, sprite) = (&project["targets"][0], &project["targets"][1]);
        for (kind, name) in [("variables", "hp"), ("variables", "origin_x"), ("lists", "names"), ("lists", "bag")] {
            assert!(has(sprite, kind, name) && !has(stage, kind, name), "{name}");
        }
        // `sprite` stays usable as a name.
        assert!(has(stage, "variables", "score") && has(stage, "variables", "sprite"));
        let names = sprite["lists"].as_object().unwrap().values().find(|entry| entry[0] == "names").unwrap();
        assert_eq!(names[1], json!(["a", "b"]));
    }

    #[test]
    fn sprite_declarations_are_rejected_outside_module_scope() {
        for source in [
            "fn f() { sprite var x: int = 1 }",
            "event Scratch.Events.greenFlag { sprite var x: int = 1 }",
            "if true { sprite const x: int = 1 }",
        ] {
            let error = compile_source(source).unwrap_err();
            assert!(error.contains("must be declared at module scope"), "{error}");
        }
        assert!(compile_source("sprite const x: int = 1\nx = 2").is_err());
    }
}
