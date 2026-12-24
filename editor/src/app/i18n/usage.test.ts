// Reads the editor's sources with the TypeScript compiler (types, not text) to check how the code uses the dictionary.
import path from 'node:path';
import {
  isCallExpression, isIdentifier, isNoSubstitutionTemplateLiteral, isObjectLiteralExpression, isSpreadAssignment, isStringLiteral,
} from 'typescript/ast/is';
import type { CallExpression, Expression, Node } from 'typescript/ast';
import { API, SymbolFlags } from 'typescript/sync';
import type { Type } from 'typescript/sync';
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
  params: Expression | undefined;
}

const editor = path.resolve(import.meta.dirname, '..', '..', '..');
const i18nDir = path.join(editor, 'src', 'app', 'i18n') + path.sep;
const dictionary = en as Record<string, string>;
const placeholders = (text: string) => new Set([...text.matchAll(/\{([A-Za-z]+)\}/g)].map((match) => match[1]!));
const same = (a: Set<string>, b: Set<string>) => a.size === b.size && [...a].every((name) => b.has(name));

let calls: Call[] = [];
let tableKeys = new Set<string>();

beforeAll(() => {
  const api = new API({ cwd: editor });
  const config = path.join(editor, 'tsconfig.json');
  const { program, checker } = api.createSnapshot({ openProjects: [config] }).getConfiguredProject(config)!;
  const dictionaryPath = program.getSourceFile(`${i18nDir}index.ts`)!.path;
  // an indexed access into a table typed TranslationKey loses the alias name but keeps every key
  const isKeyType = (type: Type) =>
    type.getAliasSymbol()?.name === 'TranslationKey' || (type.isUnionType() && type.getTypes().length === Object.keys(dictionary).length);
  const isDictionaryCall = (call: CallExpression): 't' | 'tp' | null => {
    if (!isIdentifier(call.expression) || (call.expression.text !== 't' && call.expression.text !== 'tp')) return null;
    let symbol = checker.getSymbolAtLocation(call.expression);
    if (symbol && symbol.flags & SymbolFlags.Alias) symbol = checker.getAliasedSymbol(symbol);
    return symbol?.declarations.some((d) => d.path === dictionaryPath) ? call.expression.text : null;
  };
  const found: Call[] = [];
  const tables = new Set<string>();
  for (const fileName of program.getSourceFileNames()) {
    const inSource = fileName.startsWith(path.join(editor, 'src') + path.sep) && !fileName.includes('.test.');
    const dictionaryFile = fileName.startsWith(i18nDir) && !fileName.endsWith('labels.ts');
    if (!inSource || dictionaryFile) continue;
    const file = program.getSourceFile(fileName)!;
    const visit = (node: Node): void => {
      if (isStringLiteral(node) || isNoSubstitutionTemplateLiteral(node)) {
        const contextual = checker.getContextualType(node);
        if (contextual && isKeyType(checker.getNonNullableType(contextual))) tables.add(node.text);
      }
      if (isCallExpression(node)) {
        const name = isDictionaryCall(node);
        if (name) {
          const type = checker.getTypeAtLocation(node.arguments[0]!);
          const members = type.isUnionType() ? type.getTypes() : [type];
          const literals = members.filter((member) => member.isStringLiteralType());
          if (!isKeyType(type) && literals.length !== members.length) {
            throw new Error(`${fileName}: the key of a ${name} call is neither a literal nor TranslationKey`);
          }
          found.push({
            where: `${path.relative(editor, fileName)}:${file.getLineAndCharacterOfPosition(node.getStart()).line + 1}`,
            plural: name === 'tp',
            keys: isKeyType(type) ? null : literals.map((member) => member.value),
            params: node.arguments[name === 'tp' ? 2 : 1],
          });
        }
      }
      node.forEachChild(visit);
    };
    visit(file);
  }
  calls = found;
  tableKeys = tables;
  return () => api.close();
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
      if (call.params && !isObjectLiteralExpression(call.params)) problems.push(`${call.where}: params is not an object literal`);
      for (const property of call.params && isObjectLiteralExpression(call.params) ? call.params.properties : []) {
        if (isSpreadAssignment(property)) problems.push(`${call.where}: params has a spread`);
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
    expect(plural.size).toBe(6);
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
    expect([...keys].filter((key) => !used.has(key)).sort()).toEqual([]);
  });
});
