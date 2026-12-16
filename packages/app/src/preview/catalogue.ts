import type { SectionId } from './data';

/** Status of every shadcn/ui base-vega catalogue entry (inventory of 2026-12-16, docs/ui/COMPONENT-COVERAGE.md). */
export type EntryStatus =
  'existing' | 'adopted' | 'composition' | 'pattern' | 'blockedDeps' | 'blockedCompat';

export interface CatalogueEntry {
  /** Registry item name (also the docs slug). */
  name: string;
  /** Name shown in the official docs. */
  officialName: string;
  status: EntryStatus;
  /** Showcase section that demonstrates it, or null when only listed. */
  section: SectionId | null;
}

export const DOCS_BASE = 'https://ui.shadcn.com/docs/components/base/';

export function docsUrl(name: string): string {
  // sonner and form have no Base UI docs page; the components index is the stable official entry point
  if (name === 'sonner' || name === 'form') return 'https://ui.shadcn.com/docs/components';
  return `${DOCS_BASE}${name}`;
}

export const CATALOGUE: readonly CatalogueEntry[] = [
  { name: 'accordion', officialName: 'Accordion', status: 'existing', section: 'menus' },
  { name: 'alert', officialName: 'Alert', status: 'existing', section: 'primitives' },
  { name: 'alert-dialog', officialName: 'Alert Dialog', status: 'existing', section: 'overlays' },
  { name: 'aspect-ratio', officialName: 'Aspect Ratio', status: 'adopted', section: 'display' },
  { name: 'attachment', officialName: 'Attachment', status: 'adopted', section: 'ai' },
  { name: 'avatar', officialName: 'Avatar', status: 'adopted', section: 'display' },
  { name: 'badge', officialName: 'Badge', status: 'existing', section: 'buttons' },
  { name: 'breadcrumb', officialName: 'Breadcrumb', status: 'adopted', section: 'display' },
  { name: 'bubble', officialName: 'Bubble', status: 'adopted', section: 'ai' },
  { name: 'button', officialName: 'Button', status: 'existing', section: 'buttons' },
  { name: 'button-group', officialName: 'Button Group', status: 'existing', section: 'primitives' },
  { name: 'calendar', officialName: 'Calendar', status: 'adopted', section: 'inputs' },
  { name: 'card', officialName: 'Card', status: 'existing', section: 'display' },
  { name: 'carousel', officialName: 'Carousel', status: 'adopted', section: 'display' },
  { name: 'chart', officialName: 'Chart', status: 'blockedDeps', section: null },
  { name: 'checkbox', officialName: 'Checkbox', status: 'existing', section: 'forms' },
  { name: 'code-block', officialName: 'Code Block', status: 'blockedDeps', section: null },
  { name: 'collapsible', officialName: 'Collapsible', status: 'existing', section: 'menus' },
  { name: 'combobox', officialName: 'Combobox', status: 'adopted', section: 'inputs' },
  { name: 'command', officialName: 'Command', status: 'blockedCompat', section: null },
  { name: 'context-menu', officialName: 'Context Menu', status: 'adopted', section: 'navigation' },
  { name: 'data-table', officialName: 'Data Table', status: 'pattern', section: 'table' },
  { name: 'date-picker', officialName: 'Date Picker', status: 'composition', section: 'inputs' },
  { name: 'dialog', officialName: 'Dialog', status: 'existing', section: 'overlays' },
  { name: 'direction', officialName: 'Direction', status: 'adopted', section: 'inputs' },
  { name: 'drawer', officialName: 'Drawer', status: 'adopted', section: 'panels' },
  { name: 'dropdown-menu', officialName: 'Dropdown Menu', status: 'existing', section: 'menus' },
  { name: 'empty', officialName: 'Empty', status: 'existing', section: 'primitives' },
  { name: 'field', officialName: 'Field', status: 'existing', section: 'primitives' },
  { name: 'hover-card', officialName: 'Hover Card', status: 'adopted', section: 'display' },
  { name: 'input', officialName: 'Input', status: 'existing', section: 'forms' },
  { name: 'input-group', officialName: 'Input Group', status: 'existing', section: 'primitives' },
  { name: 'input-otp', officialName: 'Input OTP', status: 'adopted', section: 'inputs' },
  { name: 'item', officialName: 'Item', status: 'adopted', section: 'display' },
  { name: 'kbd', officialName: 'Kbd', status: 'existing', section: 'primitives' },
  { name: 'label', officialName: 'Label', status: 'existing', section: 'forms' },
  { name: 'marker', officialName: 'Marker', status: 'adopted', section: 'ai' },
  { name: 'menubar', officialName: 'Menubar', status: 'adopted', section: 'navigation' },
  { name: 'message', officialName: 'Message', status: 'adopted', section: 'ai' },
  { name: 'message-scroller', officialName: 'Message Scroller', status: 'adopted', section: 'ai' },
  { name: 'native-select', officialName: 'Native Select', status: 'adopted', section: 'inputs' },
  {
    name: 'navigation-menu',
    officialName: 'Navigation Menu',
    status: 'adopted',
    section: 'navigation',
  },
  { name: 'pagination', officialName: 'Pagination', status: 'existing', section: 'table' },
  { name: 'popover', officialName: 'Popover', status: 'existing', section: 'overlays' },
  { name: 'progress', officialName: 'Progress', status: 'existing', section: 'feedback' },
  { name: 'questionnaire', officialName: 'Questionnaire', status: 'adopted', section: 'ai' },
  { name: 'radio-group', officialName: 'Radio Group', status: 'existing', section: 'forms' },
  { name: 'resizable', officialName: 'Resizable', status: 'adopted', section: 'panels' },
  { name: 'scroll-area', officialName: 'Scroll Area', status: 'existing', section: 'display' },
  { name: 'select', officialName: 'Select', status: 'existing', section: 'forms' },
  { name: 'separator', officialName: 'Separator', status: 'existing', section: 'display' },
  { name: 'sheet', officialName: 'Sheet', status: 'existing', section: 'overlays' },
  { name: 'sidebar', officialName: 'Sidebar', status: 'adopted', section: 'navigation' },
  { name: 'skeleton', officialName: 'Skeleton', status: 'existing', section: 'feedback' },
  { name: 'slider', officialName: 'Slider', status: 'adopted', section: 'inputs' },
  { name: 'spinner', officialName: 'Spinner', status: 'existing', section: 'primitives' },
  { name: 'switch', officialName: 'Switch', status: 'existing', section: 'forms' },
  { name: 'table', officialName: 'Table', status: 'existing', section: 'table' },
  { name: 'tabs', officialName: 'Tabs', status: 'existing', section: 'menus' },
  { name: 'textarea', officialName: 'Textarea', status: 'existing', section: 'forms' },
  { name: 'toast', officialName: 'Toast', status: 'existing', section: 'feedback' },
  { name: 'toggle', officialName: 'Toggle', status: 'existing', section: 'primitives' },
  { name: 'toggle-group', officialName: 'Toggle Group', status: 'existing', section: 'primitives' },
  { name: 'tooltip', officialName: 'Tooltip', status: 'existing', section: 'overlays' },
  { name: 'trace', officialName: 'Trace', status: 'adopted', section: 'ai' },
  { name: 'typography', officialName: 'Typography', status: 'pattern', section: 'display' },
  { name: 'sonner', officialName: 'Sonner', status: 'blockedCompat', section: null },
  { name: 'form', officialName: 'Form', status: 'pattern', section: null },
];
