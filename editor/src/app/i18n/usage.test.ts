// Reads the editor's sources with the TypeScript compiler (types, not text) to check how the code uses the dictionary.
import path from 'node:path';
import ts from 'typescript';
import { beforeAll, describe, expect, it } from 'vitest';
import { aggregateFunctions } from '../../core/database';
import { PROP_TYPES } from '../../core/model';
import { blockMenu, inlineToolbar, linkMenu, slashItems, tableGripMenu, turnTargets } from '../../core/loader';
import type { EditorMenu, Label, MenuNode } from '../../core/loader';
import { en } from './strings';

interface Call {
  where: string;
  plural: boolean;
  // the keys the argument can have; null when it is the whole TranslationKey type (a cast), which a type cannot narrow
  keys: string[] | null;
  params: ts.Expression | undefined;
}

const editor = path.resolve(import.meta.dirname, '..', '..', '..');
const i18nDir = path.join(editor, 'src', 'app', 'i18n') + path.sep;
const dictionary = en as Record<string, string>;
const placeholders = (text: string) => new Set([...text.matchAll(/\{([A-Za-z]+)\}/g)].map((match) => match[1]!));
const same = (a: Set<string>, b: Set<string>) => a.size === b.size && [...a].every((name) => b.has(name));

let calls: Call[] = [];
let tableKeys = new Set<string>();

beforeAll(() => {
  const config = ts.getParsedCommandLineOfConfigFile(path.join(editor, 'tsconfig.json'), {}, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic: (d) => {
      throw new Error(ts.flattenDiagnosticMessageText(d.messageText, '\n'));
    },
  })!;
  const program = ts.createProgram(config.fileNames, config.options);
  const checker = program.getTypeChecker();
  // an indexed access into a table typed TranslationKey loses the alias name but keeps every key
  const isKeyType = (type: ts.Type) =>
    type.aliasSymbol?.name === 'TranslationKey' || (type.isUnion() && type.types.length === Object.keys(dictionary).length);
  const isDictionaryCall = (call: ts.CallExpression): 't' | 'tp' | null => {
    if (!ts.isIdentifier(call.expression) || (call.expression.text !== 't' && call.expression.text !== 'tp')) return null;
    let symbol = checker.getSymbolAtLocation(call.expression);
    if (symbol && symbol.flags & ts.SymbolFlags.Alias) symbol = checker.getAliasedSymbol(symbol);
    return symbol?.declarations?.some((d) => d.getSourceFile().fileName === `${i18nDir}index.ts`) ? call.expression.text : null;
  };
  const found: Call[] = [];
  const tables = new Set<string>();
  for (const file of program.getSourceFiles()) {
    const inSource = file.fileName.startsWith(path.join(editor, 'src') + path.sep) && !file.fileName.includes('.test.');
    const dictionaryFile = file.fileName.startsWith(i18nDir) && !file.fileName.endsWith('labels.ts');
    if (!inSource || dictionaryFile) continue;
    const visit = (node: ts.Node): void => {
      if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
        const contextual = checker.getContextualType(node);
        if (contextual && isKeyType(checker.getNonNullableType(contextual))) tables.add(node.text);
      }
      if (ts.isCallExpression(node)) {
        const name = isDictionaryCall(node);
        if (name) {
          const type = checker.getTypeAtLocation(node.arguments[0]!);
          const members = type.isUnion() ? type.types : [type];
          if (!isKeyType(type) && !members.every((member) => member.isStringLiteral())) {
            throw new Error(`${file.fileName}: the key of a ${name} call is neither a literal nor TranslationKey`);
          }
          found.push({
            where: `${path.relative(editor, file.fileName)}:${file.getLineAndCharacterOfPosition(node.getStart()).line + 1}`,
            plural: name === 'tp',
            keys: isKeyType(type) ? null : members.map((member) => (member as ts.StringLiteralType).value),
            params: node.arguments[name === 'tp' ? 2 : 1],
          });
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(file);
  }
  calls = found;
  tableKeys = tables;
}, 120_000);

describe('call sites fill their placeholders', () => {
  it('finds literal and plural translation calls used in the block footer', () => {
    expect(calls.some((call) => !call.plural && call.keys?.includes('editor.blockCounts'))).toBe(true);
    expect(calls.some((call) => call.plural && call.keys?.includes('editor.blockWords'))).toBe(true);
  });

  it('writes every placeholder of every key it can read, and nothing else', () => {
    const problems: string[] = [];
    for (const call of calls) {
      if (!call.keys) continue;
      const names = new Set<string>();
      if (call.params && !ts.isObjectLiteralExpression(call.params)) problems.push(`${call.where}: params is not an object literal`);
      for (const property of call.params && ts.isObjectLiteralExpression(call.params) ? call.params.properties : []) {
        if (ts.isSpreadAssignment(property)) problems.push(`${call.where}: params has a spread`);
        else names.add(property.name!.getText().replace(/^['"]|['"]$/g, ''));
      }
      for (const key of call.keys) {
        const text = dictionary[key];
        if (text === undefined) {
          problems.push(`${call.where}: ${key} is not in the dictionary`);
          continue;
        }
        const wanted = placeholders(text);
        const given = new Set(names);
        if (call.plural) {
          wanted.delete('count');
          given.delete('count');
        }
        if (!same(wanted, given)) problems.push(`${call.where}: ${key} has {${[...wanted]}} but the call gives ${[...given]}`);
      }
    }
    expect(problems).toEqual([]);
  });

  it('gives every plural key a singular with the same placeholders', () => {
    const plural = new Set(calls.filter((call) => call.plural).flatMap((call) => call.keys!));
    expect(plural.size).toBe(5);
    for (const key of plural) {
      const one = dictionary[`${key}One`];
      expect(one, `${key}One`).toBeDefined();
      const base = placeholders(dictionary[key]!);
      const singular = placeholders(one!);
      base.delete('count');
      singular.delete('count');
      expect(singular).toEqual(base);
    }
  });
});

describe('no unused key', () => {
  it('has exactly the keys the code can use', () => {
    const used = new Set(tableKeys);
    for (const call of calls) {
      for (const key of call.keys ?? []) {
        used.add(key);
        if (call.plural) used.add(`${key}One`);
      }
    }
    // the calculation names are cast from a value (TableView.tsx, ViewPanels.tsx)
    for (const type of [...PROP_TYPES, 'title' as const]) aggregateFunctions(type).forEach((fn) => used.add(`database.calc.${fn}`));

    // At runtime the Rust tables supply these keys; they have no string literals in the TS AST.
    const addLabel = ({ key, params }: Label) => {
      const colour = params?.colour;
      const text = dictionary[key];
      expect(text, key).toBeDefined();
      expect(placeholders(text!), key).toEqual(new Set(colour ? ['colour'] : []));
      used.add(key);
      if (colour) {
        const name = dictionary[colour];
        expect(name, colour).toBeDefined();
        expect(placeholders(name!), colour).toEqual(new Set());
        used.add(colour);
      }
    };
    const addEntries = (entries: MenuNode[]) => {
      for (const entry of entries) {
        if ('label' in entry) addLabel(entry.label);
        if ('submenu' in entry) addEntries(entry.submenu);
      }
    };
    const addMenu = ({ surface, entries }: EditorMenu) => {
      addLabel(surface.label);
      if (surface.search) addLabel(surface.search);
      if (surface.noResults) addLabel(surface.noResults);
      addEntries(entries);
    };
    for (const item of slashItems()) {
      used.add(item.titleKey).add(item.descriptionKey).add(item.keywordsKey);
      used.add(`slash.sections.${item.section}`);
      if (item.action.kind === 'sourceDialog') used.add(item.action.titleKey);
    }
    for (const entry of turnTargets()) used.add(entry.titleKey);
    for (const item of [...inlineToolbar(), ...linkMenu()]) {
      if ('label' in item) addLabel(item.label);
    }
    const facts = { text: 'x', editedKnown: false, counts: { words: 1, characters: 1 } };
    for (const block of [
      { nodeType: 'paragraph' }, { nodeType: 'unknown' }, { nodeType: 'image', fileId: 'a.png' },
      { nodeType: 'callout' }, { nodeType: 'callout', icon: 'none' },
    ]) addMenu(blockMenu({ ...facts, ...block }));
    for (const axis of ['row', 'column'] as const) addMenu(tableGripMenu(axis, 0, 2, 2, false));

    const keys = new Set(Object.keys(dictionary));
    expect([...used].filter((key) => !keys.has(key)).sort()).toEqual([]);
    // The dictionary retains this heading even though no row uses it.
    expect([...keys].filter((key) => !used.has(key)).sort()).toEqual(['slash.sections.more']);
  });
});
