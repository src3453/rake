#!/usr/bin/env node
// Generates src/compiler/builtins/generated_extension_blocks.rs from the extensions that
// ship with scratch-vm, so that Rake can call them without hand-written block tables.
//
//   node tools/extract_extensions.mjs [path/to/scratch-vm] [output.rs]
//
// The default scratch-vm is the TurboWarp checkout that `ide/gui/setup.mjs` prepares.
// The generated file is committed, so building Rake never needs scratch-vm.
//
// Naming follows the hand-written Pen and Music blocks:
//   namespace  Scratch.Extension.<PascalCaseName>      (NAMESPACES below)
//   function   the block's opcode, already camelCase    speakAndWait
//   argument   the argument name in lowerCamelCase      MOTOR_ID -> motorId
//
// Pen and Music keep their hand-written, shorter names and are not generated.
// Hat blocks become `event` handlers: Scratch.Extension.Microbit.whenButtonPressed("A").
// Buttons, labels, hidden blocks, and `matrix` arguments are skipped until Rake can express
// them; the skipped list is printed when the script runs.
import fs from 'node:fs';
import path from 'node:path';
import Module from 'node:module';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const vmRoot = path.resolve(process.argv[2] ?? path.join(here, '../ide/gui/scratch-gui/node_modules/scratch-vm'));
const outputPath = path.resolve(process.argv[3] ?? path.join(here, '../src/compiler/builtins/generated_extension_blocks.rs'));

// Extension ID -> [scratch-vm directory, Rake namespace name].
const EXTENSIONS = {
    pen: ['scratch3_pen', 'Pen'],
    music: ['scratch3_music', 'Music'],
    wedo2: ['scratch3_wedo2', 'Wedo2'],
    microbit: ['scratch3_microbit', 'Microbit'],
    text2speech: ['scratch3_text2speech', 'Text2Speech'],
    translate: ['scratch3_translate', 'Translate'],
    videoSensing: ['scratch3_video_sensing', 'VideoSensing'],
    ev3: ['scratch3_ev3', 'Ev3'],
    makeymakey: ['scratch3_makeymakey', 'MakeyMakey'],
    boost: ['scratch3_boost', 'Boost'],
    gdxfor: ['scratch3_gdx_for', 'GdxFor'],
    tw: ['tw', 'TurboWarp'],
};
// Hand-written in extension_blocks.rs; only listed so their opcodes map to an extension ID.
const HANDWRITTEN = new Set(['pen', 'music']);
// Not part of Scratch's own block set: only TurboWarp loads these.
const TURBOWARP_ONLY = new Set(['tw']);

// A reporter's value type is not part of its definition. Everything else is a Scratch value.
const RESULT_TYPES = {
    translate_getTranslate: 'Text',
    translate_getViewerLanguage: 'Text',
    videoSensing_videoOn: 'Float',
    wedo2_getDistance: 'Float',
    wedo2_getTiltAngle: 'Float',
    microbit_getTiltAngle: 'Float',
    ev3_getMotorPosition: 'Float',
    ev3_getDistance: 'Float',
    ev3_getBrightness: 'Float',
    boost_getMotorPosition: 'Float',
    boost_getTiltAngle: 'Float',
    gdxfor_getForce: 'Float',
    gdxfor_getTilt: 'Float',
    gdxfor_getSpinSpeed: 'Float',
    gdxfor_getAcceleration: 'Float',
    tw_getLastKeyPressed: 'Text',
};

// Defaults that scratch-vm computes from the editor or the browser; a fixed value is used.
const DEFAULT_OVERRIDES = {
    'text2speech_setLanguage.LANGUAGE': 'en',
    'translate_getTranslate.LANGUAGE': 'en',
};

const warnings = [];

function loadInfo(id) {
    const [directory] = EXTENSIONS[id];
    // Extension modules import images and the VM at load time; only getInfo() is needed.
    const stand = () => new Proxy(function () {}, {
        get: (target, key) => (key === Symbol.toPrimitive ? () => 0 : key === 'then' ? undefined : stand()),
        apply: () => stand(),
        construct: () => stand(),
        set: () => true,
    });
    const load = Module._load;
    Module._load = function (request, ...rest) {
        if (/\.(svg|png|mp3|wav)$/.test(request) || request.includes('!')) return '';
        try {
            return load.call(this, request, ...rest);
        } catch (error) {
            if (error.code === 'MODULE_NOT_FOUND') return stand();
            throw error;
        }
    };
    const warn = console.warn;
    console.warn = () => {};
    try {
        const Extension = Module.createRequire(path.join(vmRoot, 'package.json'))(
            path.join(vmRoot, 'src/extensions', directory));
        let instance;
        try {
            instance = new Extension(stand());
        } catch {
            instance = Object.create(Extension.prototype);
            instance.runtime = stand();
        }
        return instance.getInfo();
    } finally {
        Module._load = load;
        console.warn = warn;
    }
}

const lowerCamel = (name) => {
    const words = name.split(/[^A-Za-z0-9]+/).filter(Boolean);
    return words
        .map((word, index) => {
            const text = word === word.toUpperCase() ? word.toLowerCase() : word;
            return index === 0 ? text[0].toLowerCase() + text.slice(1) : text[0].toUpperCase() + text.slice(1);
        })
        .join('');
};

const rustString = (text) => JSON.stringify(String(text));

function menuItems(info, menuName) {
    const menu = info.menus?.[menuName];
    if (!menu || menu.acceptReporters !== true || !Array.isArray(menu.items)) {
        throw new Error(`${info.id}: menu ${menuName} is not a static menu that accepts reporters`);
    }
    return menu.items.map((item) => String(typeof item === 'object' ? item.value : item));
}

function describe(info, block, argumentNames) {
    let text = block.text.replace(/\[([A-Z0-9_]+)\]/g, (_, name) => `<${argumentNames[name] ?? lowerCamel(name)}>`);
    const menus = [];
    for (const [name, argument] of Object.entries(block.arguments ?? {})) {
        if (!argument.menu) continue;
        const items = menuItems(info, argument.menu);
        const shown = items.length > 12 ? `${items.slice(0, 12).join(', ')}, ...` : items.join(', ');
        menus.push(`${argumentNames[name]}: ${shown}`);
    }
    return `Scratch block "${text}".${menus.length ? ` Menu values - ${menus.join('; ')}.` : ''}`;
}

function convert(info, block) {
    if (block.hideFromPalette) return { skip: 'hidden' };
    const blockType = block.blockType ?? 'command';
    if (!['command', 'reporter', 'Boolean', 'hat'].includes(blockType)) return { skip: blockType };
    const isHat = blockType === 'hat';
    const argumentNames = {};
    const entries = [];
    const eventArguments = [];
    for (const [name, argument] of Object.entries(block.arguments ?? {})) {
        argumentNames[name] = lowerCamel(name);
        if (argument.type === 'matrix') return { skip: 'matrix argument' };
        if (argument.type === 'image') return { skip: 'image argument' };
        const label = rustString(argumentNames[name]);
        const input = rustString(name);
        if (isHat && !['number', 'string', 'angle'].includes(argument.type)) return { skip: `${argument.type} argument` };
        if (argument.menu) {
            const key = `${info.id}_${block.opcode}.${name}`;
            const fallback = DEFAULT_OVERRIDES[key] ?? String(argument.defaultValue ?? menuItems(info, argument.menu)[0]);
            eventArguments.push({ label, input, menu: [`${info.id}_menu_${argument.menu}`, argument.menu], fallback, number: false });
            entries.push(`builtin_menu_arg(${label}, ${input}, ${rustString(`${info.id}_menu_${argument.menu}`)}, ${rustString(argument.menu)}, ${rustString(fallback)})`);
        } else if (argument.type === 'color') {
            entries.push(`builtin_color_arg(${label}, ${input})`);
        } else if (argument.type === 'note') {
            entries.push(`builtin_arg(${label}, ${input}, Note)`);
        } else if (argument.type === 'Boolean') {
            entries.push(`builtin_arg(${label}, ${input}, Boolean)`);
        } else if (['number', 'string', 'angle'].includes(argument.type)) {
            entries.push(`builtin_arg(${label}, ${input}, Value)`);
            eventArguments.push({ label, input, menu: null, fallback: String(argument.defaultValue ?? ''), number: argument.type !== 'string' });
        } else {
            return { skip: `${argument.type} argument` };
        }
    }
    let result = 'None';
    if (blockType === 'Boolean') result = 'Some(Type::Bool)';
    else if (blockType === 'reporter') result = `Some(Type::${RESULT_TYPES[`${info.id}_${block.opcode}`] ?? 'ScratchValue'})`;
    return {
        isHat,
        eventArguments,
        opcode: `${info.id}_${block.opcode}`,
        member: block.opcode,
        result,
        entries,
        description: describe(info, block, argumentNames),
        spriteOnly: block.filter?.length === 1 && block.filter[0] === 'sprite',
    };
}

const vmVersion = JSON.parse(fs.readFileSync(path.join(vmRoot, 'package.json'), 'utf8')).version;
const generated = [];
const events = [];
const spriteOnly = [];
const ids = [];

for (const id of Object.keys(EXTENSIONS)) {
    const info = loadInfo(id);
    if (info.id !== id) throw new Error(`expected extension ${id}, found ${info.id}`);
    ids.push(id);
    const [, namespace] = EXTENSIONS[id];
    const blocks = [];
    for (const block of info.blocks.filter((entry) => entry && entry.opcode)) {
        const converted = convert(info, block);
        if (converted.skip) {
            warnings.push(`${id}_${block.opcode}: skipped (${converted.skip})`);
            continue;
        }
        if (converted.spriteOnly) spriteOnly.push(converted.opcode);
        if (converted.isHat) {
            if (!HANDWRITTEN.has(id)) events.push({ ...converted, id, namespace });
            continue;
        }
        blocks.push(converted);
    }
    if (HANDWRITTEN.has(id)) continue;
    generated.push({ id, namespace, blocks });
}

let source = `// @generated by tools/extract_extensions.mjs from scratch-vm ${vmVersion}. Do not edit by hand;\n`;
source += `// change the script (names, result types, defaults) and run it again.\n\n`;
source += `/// Every Scratch extension ID that Rake knows, including the hand-written Pen and Music.\n`;
source += `const EXTENSION_IDS: &[&str] = &[${ids.map(rustString).join(', ')}];\n\n`;
source += `/// Extensions that only TurboWarp loads.\n`;
source += `const TURBOWARP_ONLY_EXTENSIONS: &[&str] = &[${[...TURBOWARP_ONLY].map(rustString).join(', ')}];\n\n`;
source += `/// Generated blocks that scratch-vm limits to sprites.\n`;
source += `const GENERATED_SPRITE_ONLY_OPCODES: &[&str] = &[${spriteOnly.map(rustString).join(', ')}];\n\n`;
source += `/// Hat blocks, as \`event\` handlers. The two tables have the same order.\n`;
source += `const GENERATED_EVENT_DESCRIPTIONS: &[BuiltinEventDescription] = &[\n`;
for (const event of events) {
    const parameters = event.eventArguments.map((entry) => `(${entry.label}, ${entry.number ? '"number"' : '"text"'})`);
    const signature = `${event.member}${parameters.length ? `(${event.eventArguments.map((entry) => `${JSON.parse(entry.label)}: ${entry.number ? 'number' : 'text'}`).join(', ')})` : ''}`;
    source += `    BuiltinEventDescription {\n        name: ${rustString(`Scratch.Extension.${event.namespace}.${event.member}`)},\n        member: ${rustString(event.member)},\n`;
    source += `        signature: ${rustString(signature)},\n        description: ${rustString(event.description)},\n`;
    source += `        extension: Some(${rustString(event.id)}),\n        parameters: &[${parameters.join(', ')}],\n    },\n`;
}
source += `];\n\nconst GENERATED_EVENT_BLOCKS: &[ExtensionEventBlock] = &[\n`;
for (const event of events) {
    const args = event.eventArguments.map((entry) => `ExtensionEventArgument { input: ${entry.input}, menu: ${entry.menu ? `Some((${rustString(entry.menu[0])}, ${rustString(entry.menu[1])}))` : 'None'}, default: ${rustString(entry.fallback)}, number: ${entry.number} }`);
    source += `    ExtensionEventBlock { name: ${rustString(`Scratch.Extension.${event.namespace}.${event.member}`)}, opcode: ${rustString(event.opcode)}, arguments: &[${args.join(', ')}] },\n`;
}
source += `];\n\n`;
source += `fn generated_extension_blocks() -> Vec<BuiltinBlock> {\n    use BuiltinInputKind::{__KINDS__};\n    let mut blocks = Vec::new();\n`;
for (const { id, namespace, blocks } of generated) {
    source += `    let mut ${id.toLowerCase()}_blocks = vec![\n`;
    for (const block of blocks) {
        source += `        builtin_block_entry(\n            ${rustString(`Scratch.Extension.${namespace}.${block.member}`)},\n            ${rustString(block.opcode)},\n            ${block.result},\n`;
        source += `            vec![${block.entries.join(', ')}],\n            vec![],\n            ${rustString(block.description)},\n        ),\n`;
    }
    source += `    ];\n    mark_extension(&mut ${id.toLowerCase()}_blocks, ${rustString(id)});\n    blocks.extend(${id.toLowerCase()}_blocks);\n`;
}
source += `    blocks\n}\n`;

const kinds = ['Boolean', 'Note', 'Value'].filter((kind) => source.includes(`, ${kind})`));
fs.writeFileSync(outputPath, source.replace('__KINDS__', kinds.join(', ')));
const count = generated.reduce((total, entry) => total + entry.blocks.length, 0);
console.log(`wrote ${count} blocks from ${generated.length} extensions to ${path.relative(process.cwd(), outputPath)}`);
for (const warning of warnings) console.log(`  ${warning}`);
process.exit(0); // extensions leave timers behind
