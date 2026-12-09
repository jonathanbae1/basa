import type { ButtonAction, ButtonDef } from '../buttons/executor';
import { parseButton } from '../buttons/executor';
import type { PageLinkOptions } from './PageLink';
import { getState, pathOf } from '../../host/workspace';
import { templateTitle, templatesOf } from '../../core/database';
import { t } from '../i18n';
import { vaultPageTemplates } from '../components/TemplateStrip';

type PickerPage = { id: string; title: string; path: string };

function templateChoices(destination: string): PickerPage[] {
  const state = getState();
  const root = Object.values(state.pages).find(page => page.kind === 'templates' && !page.parentId && page.trashedAt === null);
  if (!root) return [];
  const isUnderRoot = (id: string): boolean => {
    const seen = new Set<string>();
    let parent = state.pages[id]?.parentId;
    while (parent && !seen.has(parent)) {
      if (parent === root.id) return true;
      seen.add(parent);
      parent = state.pages[parent]?.parentId;
    }
    return false;
  };
  const target = destination.slice(2, -2);
  const pages = Object.values(state.pages);
  const byPath = pages.find(page => pathOf(page.id)?.replace(/\.md$/i, '') === target);
  const byTitle = pages.filter(page => page.title === target && page.trashedAt === null);
  const id = byPath?.id ?? (byTitle.length === 1 ? byTitle[0]?.id : undefined);
  const databaseTemplates = id && state.pages[id]?.database ? templatesOf(state, id).filter(page => isUnderRoot(page.id)) : [];
  return [...vaultPageTemplates(state.pages), ...databaseTemplates].flatMap(page => {
    const path = pathOf(page.id);
    return path ? [{ id: page.id, title: templateTitle(page) ?? t('database.untitledTemplate'), path }] : [];
  });
}

export function buttonEditor(button: ButtonDef, findPages: PageLinkOptions['findPages'], save: (button: ButtonDef) => void): HTMLElement {
  const panel = document.createElement('div');
  panel.className = 'button-editor';
  const label = document.createElement('input');
  label.setAttribute('aria-label', 'Button label');
  label.value = button.label;
  const actions = button.actions.map(action => ({ ...action }));
  const list = document.createElement('div');
  const draw = () => {
    list.replaceChildren();
    actions.forEach((action, index) => {
      const row = document.createElement('fieldset');
      const legend = document.createElement('legend'); legend.textContent = `Action ${index + 1}: ${action.do}`; row.append(legend);
      const picker = (title: string, value: string, update: (value: string) => void, optional = false, pages = findPages('')) => {
        const select = document.createElement('select'); select.setAttribute('aria-label', title);
        const blank = document.createElement('option'); blank.value = ''; blank.textContent = optional ? 'None' : `Choose ${title}`; select.append(blank);
        for (const page of pages) {
          const option = document.createElement('option');
          const path = page.path.replace(/\.md$/i, '');
          option.value = `[[${path}]]`; option.textContent = page.title || path; select.append(option);
        }
        if (value && !Array.from(select.options).some(option => option.value === value)) {
          const option = document.createElement('option'); option.value = value; option.textContent = title === 'Template' ? 'Unavailable template' : value; option.disabled = true; select.append(option);
        }
        select.value = value;
        select.addEventListener('change', () => update(select.value)); row.append(select);
      };
      if (action.do === 'add') {
        picker('Destination', action.into, value => { action.into = value; delete action.template; draw(); });
        picker('Template', action.template ?? '', value => { if (value) action.template = value; else delete action.template; }, true, templateChoices(action.into));
        const open = document.createElement('input'); open.type = 'checkbox'; open.checked = action.open ?? false; open.setAttribute('aria-label', 'Open created page');
        open.addEventListener('change', () => { action.open = open.checked; }); row.append(open);
      }
      if (action.do === 'open') picker('Page', action.page, value => { action.page = value; });
      if (action.do === 'insert') {
        const markdown = document.createElement('textarea'); markdown.setAttribute('aria-label', 'Markdown'); markdown.value = action.markdown;
        markdown.addEventListener('input', () => { action.markdown = markdown.value; }); row.append(markdown);
      }
      if (action.do === 'set' || action.do === 'add') {
        const values = document.createElement('textarea'); values.setAttribute('aria-label', 'Property values as JSON'); values.value = JSON.stringify(action.values ?? {});
        values.addEventListener('input', () => { try { action.values = JSON.parse(values.value); values.setCustomValidity(''); } catch { values.setCustomValidity('Invalid JSON'); } }); row.append(values);
      }
      const remove = document.createElement('button'); remove.type = 'button'; remove.textContent = 'Remove action';
      remove.addEventListener('click', () => { actions.splice(index, 1); draw(); }); row.append(remove); list.append(row);
    });
  };
  const kind = document.createElement('select'); kind.setAttribute('aria-label', 'Action type');
  for (const name of ['add', 'set', 'insert', 'open']) { const option = document.createElement('option'); option.value = name; option.textContent = name; kind.append(option); }
  const add = document.createElement('button'); add.type = 'button'; add.textContent = 'Add action';
  add.addEventListener('click', () => {
    const action: ButtonAction = kind.value === 'add' ? { do: 'add', into: '' } : kind.value === 'set' ? { do: 'set', values: {} } : kind.value === 'insert' ? { do: 'insert', markdown: '' } : { do: 'open', page: '' };
    actions.push(action); draw();
  });
  const commit = document.createElement('button'); commit.type = 'button'; commit.textContent = 'Save button';
  commit.addEventListener('click', () => {
    const definition = parseButton({ label: label.value, actions });
    if (!definition || Array.from(panel.querySelectorAll('textarea')).some(input => !input.checkValidity())) { getHostError(); return; }
    save(definition); panel.remove();
  });
  const warning = document.createElement('div'); warning.setAttribute('role', 'alert');
  function getHostError() { warning.textContent = 'Complete the action fields and use valid property values.'; }
  const cancel = document.createElement('button'); cancel.type = 'button'; cancel.textContent = 'Cancel'; cancel.addEventListener('click', () => panel.remove());
  panel.append(label, list, kind, add, commit, cancel, warning); draw(); return panel;
}
