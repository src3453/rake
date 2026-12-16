import {expect, test} from "bun:test";
import {exportMonitors, formatScene} from "../gui/overlay/src/lib/rake/scene-export.js";

test("scene export preserves the selected runtime", () => {
    const text = formatScene({
        name: "Main",
        runtime: "turbowarp",
        stage: {backdrops: [], currentBackdrop: 0, sounds: [], scripts: [], volume: 100, tempo: 60},
        sprites: []
    });

    expect(text).toContain('runtime: "turbowarp"');
});

test("scene export omits the default Scratch runtime", () => {
    const text = formatScene({
        name: "Main",
        runtime: "scratch",
        stage: {backdrops: [], currentBackdrop: 0, sounds: [], scripts: [], volume: 100, tempo: 60},
        sprites: []
    });

    expect(text).not.toContain("runtime:");
});

test("scene export keeps the monitors of compiled variables", () => {
    const variable = (id, name, extra) => ({
        id, opcode: "data_variable", params: {VARIABLE: name}, mode: "default", x: 85, y: 5, visible: true, ...extra
    });
    const listMonitor = (id, name, extra) => ({
        id, opcode: "data_listcontents", params: {LIST: name}, mode: "list", visible: true, ...extra
    });
    const records = [
        variable("t0s0_v1", "score", {mode: "large"}),
        variable("t0s0_v2", "hidden", {visible: false}),
        variable("t0s0_v3", "declared", {visible: false, x: null, y: null}),
        variable("guiCreated", "other"),
        variable("t1s0_v4", "hp", {targetId: "p", spriteName: "P"}),
        listMonitor("t0s0_l1", "full", {x: 80, y: 0, width: 480, height: 360}),
        listMonitor("t0s0_l2", "items", {x: 90, y: 20, width: 0, height: 0})
    ];
    // A 640-wide stage stores positions 80 px to the right of the 480-wide layout.
    const runtime = {
        stageWidth: 640, stageHeight: 360,
        getMonitorState: () => new Map(records.map(record => [record.id, record]))
    };
    const monitors = exportMonitors(runtime, {isStage: true, id: "s"}, [{name: "declared"}]);
    const spriteMonitors = exportMonitors(runtime, {isStage: false, id: "p"}, []);
    expect(spriteMonitors.map(monitor => monitor.name)).toEqual(["hp"]);

    const text = formatScene({
        name: "Main",
        stage: {backdrops: [], currentBackdrop: 0, sounds: [], scripts: [], volume: 100, tempo: 60, monitors},
        sprites: []
    });
    expect(text.split("\n").filter(line => line.includes("monitor")).map(line => line.trim())).toEqual([
        "monitor score { position: (5, 5), maximized: true }",
        "monitor declared { visible: false }",
        "monitor full { maximized: true }",
        "monitor items { position: (10, 20), size: (100, 200) }"
    ]);
});
