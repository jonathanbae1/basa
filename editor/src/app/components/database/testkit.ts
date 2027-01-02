// shared by the tests of the database components: a mirror holding one database, a host that runs every
// command batch through the core reducer (so the screen follows what was written), and react rendering
import { act, createElement } from 'react';
import type { ReactElement } from 'react';
import { createRoot } from 'react-dom/client';
import type { Root } from 'react-dom/client';
import type { Mock } from 'vitest';
import { vi } from 'vitest';
import type { DatabaseDef, PageMeta, ViewDef } from '../../../core/model';
import type { Command, EditorHost, Result } from '../../../host/EditorHost';
import { setHost } from '../../../host/EditorHost';
import { applyMirror, beginBatch, getMirror, settleBatch } from '../../../host/mirror';
import { useWorkspace } from '../../../host/workspace';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
type MirrorInput = Parameters<typeof applyMirror>[0][number];

export interface Mounted {
  // the command batches the screen sent, in order
  execute: Mock<(commands: Command[]) => Result<void>>;
  database: () => DatabaseDef;
  page: (id: string) => PageMeta;
}

// the vault key the test host sends with its preferences
export const TEST_VAULT = 'vault-a';
let batch = 0;
// a row of the database: the page fields a test sets, the rest are filled in
export type RowInput = Omit<MirrorInput, 'path' | 'parent' | 'icon' | 'title'> & { id: string; title?: string };

export function mountDatabase(
  database: DatabaseDef,
  rows: RowInput[] = [],
  extra: MirrorInput[] = [],
): Mounted {
  applyMirror([
    { id: 'db', path: 'db.md', title: 'Jobs', icon: null, parent: null, kind: 'database', database },
    ...rows.map((row) => ({ title: row.id, ...row, path: `${row.id}.md`, icon: null, parent: 'db' }) as MirrorInput),
    ...extra,
  ]);
  // a batch the host confirmed is not replayed over the next mirror
  const execute = vi.fn((commands: Command[]) => {
    const id = `test-${++batch}`;
    const result = beginBatch(id, commands);
    settleBatch(id, result.ok);
    return result;
  });
  setHost({ execute, executeAcknowledged: async (commands: Command[]) => execute(commands), getPreferences: () => ({ vaultKey: TEST_VAULT }), subscribePreferences: () => () => {}, toast: vi.fn() } as unknown as EditorHost);
  return {
    execute,
    database: () => getMirror().pages['db']!.database!,
    page: (id) => getMirror().pages[id]!,
  };
}

const roots: Array<{ root: Root; container: HTMLElement }> = [];

export async function render(node: ReactElement): Promise<HTMLElement> {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const container = document.createElement('div');
  document.body.append(container);
  const root = createRoot(container);
  roots.push({ root, container });
  await act(async () => root.render(node));
  return container;
}

export function cleanup(): void {
  for (const { root, container } of roots.splice(0)) {
    act(() => root.unmount());
    container.remove();
  }
  document.body.replaceChildren();
}

export { act, createElement };

// the element in the page, a popover included, with this accessible name
export function byLabel<T extends HTMLElement = HTMLElement>(label: string, within: ParentNode = document.body): T {
  const found = within.querySelector<T>(`[aria-label="${label.replace(/"/g, '\\"')}"]`);
  if (!found) throw new Error(`nothing is labelled "${label}"`);
  return found;
}

export const labelled = (label: string, within: ParentNode = document.body): boolean =>
  within.querySelector(`[aria-label="${label.replace(/"/g, '\\"')}"]`) !== null;

export function byText<T extends HTMLElement = HTMLElement>(
  selector: string,
  text: string,
  within: ParentNode = document.body,
): T {
  const found = [...within.querySelectorAll<T>(selector)].find((element) => element.textContent?.trim() === text);
  if (!found) throw new Error(`no ${selector} says "${text}"`);
  return found;
}

export async function click(element: HTMLElement): Promise<void> {
  await act(async () => {
    element.click();
  });
}

// Opens the Select with this label, and gives the text of its options. The list of a focused Select is in the page too, marked closed.
export async function optionsOf(selectLabel: string): Promise<string[]> {
  await click(byLabel(selectLabel));
  return [...document.querySelectorAll('.select-popover[data-open] [role="option"]')].map((option) => option.textContent ?? '');
}

// sets the value of a controlled input or select the way typing does
export async function change(element: HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement, value: string): Promise<void> {
  const prototype =
    element instanceof HTMLSelectElement
      ? HTMLSelectElement.prototype
      : element instanceof HTMLTextAreaElement
        ? HTMLTextAreaElement.prototype
        : HTMLInputElement.prototype;
  await act(async () => {
    Object.getOwnPropertyDescriptor(prototype, 'value')!.set!.call(element, value);
    element.dispatchEvent(new Event(element instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }));
  });
}

export async function key(element: HTMLElement, name: string, init: KeyboardEventInit = {}): Promise<void> {
  await act(async () => {
    element.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...init }));
  });
}

// the last database.set a mounted screen sent
export function lastDatabase(mounted: Mounted): DatabaseDef {
  const commands = mounted.execute.mock.calls.flatMap((call) => call[0]);
  const sets = commands.filter((command): command is Extract<Command, { type: 'database.set' }> => command.type === 'database.set');
  const last = sets.at(-1);
  if (!last) throw new Error('no database.set was sent');
  return last.database;
}

function LiveDatabase({ children, viewId }: { children: (database: DatabaseDef, view: ViewDef) => ReactElement; viewId: string | undefined }) {
  const database = useWorkspace().pages['db']!.database!;
  return children(database, database.views.find((view) => view.id === viewId) ?? database.views[0]!);
}

// renders what `children` makes of the database as it is in the mirror, so it follows every change made to it
export function live(children: (database: DatabaseDef, view: ViewDef) => ReactElement, viewId?: string): ReactElement {
  return createElement(LiveDatabase, { children, viewId });
}

function LivePage({ children }: { children: (page: PageMeta) => ReactElement }) {
  return children(useWorkspace().pages['db']!);
}

// renders what `children` makes of the database page as it is in the mirror
export const livePage = (children: (page: PageMeta) => ReactElement): ReactElement =>
  createElement(LivePage, { children });

// the row of an open menu with this label
export function menuItem(label: string): HTMLButtonElement {
  const found = [...document.querySelectorAll<HTMLButtonElement>('.menu-item')].find(
    (item) => item.querySelector('.menu-label')?.textContent === label,
  );
  if (!found) throw new Error(`no menu item says "${label}"`);
  return found;
}

export const menuLabels = (): string[] =>
  [...document.querySelectorAll('.menu-item .menu-label')].map((item) => item.textContent ?? '');

export async function blur(element: HTMLElement): Promise<void> {
  await act(async () => {
    element.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  });
}

// picks an option of a Select by its label
export async function choose(selectLabel: string, optionText: string): Promise<void> {
  await click(byLabel(selectLabel));
  await click(byText('.select-popover[data-open] [role="option"]', optionText));
}
