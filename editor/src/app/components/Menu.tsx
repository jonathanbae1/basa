import type { Placement } from '@floating-ui/dom';
import type { LucideIcon } from 'lucide-react';
import { lazyOverlay } from './lazyOverlay';

export interface SubmenuEntry {
  label: string;
  submenu: MenuEntry[];
  icon?: LucideIcon;
}

export interface ActionEntry {
  label: string;
  onSelect: () => void;
  checked?: boolean;
  disabled?: boolean;
  danger?: boolean;
  // as formatShortcut takes it, `Mod+D`; the open menu runs the action on it while its search field is empty
  shortcut?: string;
  icon?: LucideIcon;
}

type Divider = { separator: true };
type Heading = { heading: string; title?: string };
type Footer = { footer: string[] };

export type MenuEntry = ActionEntry | SubmenuEntry | Divider | Heading | Footer;

export interface MenuProps {
  entries: MenuEntry[];
  label: string;
  anchor: HTMLElement | DOMRect;
  placement?: Placement;
  // a field that looks through every action, the actions of the submenus included, and the text it shows while empty
  search?: string;
  noResults?: string;
  onClose: () => void;
}

export const Menu = lazyOverlay<MenuProps>(() => import('./MenuPanel'));
