import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from '../src';
import { expectNoA11yViolations, setTheme } from './axe';

function DialogDemo() {
  return (
    <Dialog>
      <DialogTrigger render={<Button />}>Open dialog</DialogTrigger>
      <DialogContent closeLabel="Close dialog">
        <DialogHeader>
          <DialogTitle>Edit title</DialogTitle>
          <DialogDescription>Synthetic dialog.</DialogDescription>
        </DialogHeader>
        <input aria-label="Name" />
      </DialogContent>
    </Dialog>
  );
}

function SheetDemo() {
  return (
    <Sheet>
      <SheetTrigger render={<Button />}>Open sheet</SheetTrigger>
      <SheetContent closeLabel="Close sheet">
        <SheetHeader>
          <SheetTitle>Details</SheetTitle>
          <SheetDescription>Synthetic sheet.</SheetDescription>
        </SheetHeader>
        <input aria-label="Filter" />
      </SheetContent>
    </Sheet>
  );
}

function AlertDemo() {
  return (
    <AlertDialog>
      <AlertDialogTrigger render={<Button variant="destructive" />}>Delete</AlertDialogTrigger>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete this?</AlertDialogTitle>
          <AlertDialogDescription>This cannot be undone.</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

function describeElement(el: Element | null): string {
  if (!el) return 'no active element';
  const attrs = ['id', 'role', 'aria-label', 'data-base-ui-focus-guard', 'data-slot']
    .filter((a) => el.hasAttribute(a))
    .map((a) => `${a}="${el.getAttribute(a)}"`);
  return `<${el.tagName.toLowerCase()} ${attrs.join(' ')}> "${(el.textContent ?? '').slice(0, 30)}"`;
}

describe.each([
  ['Dialog', DialogDemo, 'Open dialog', 'dialog', 'Edit title'],
  ['Sheet', SheetDemo, 'Open sheet', 'dialog', 'Details'],
  ['AlertDialog', AlertDemo, 'Delete', 'alertdialog', 'Delete this?'],
] as const)('%s focus management', (_n, Demo, triggerName, role, title) => {
  it('opens with an accessible name, moves focus inside, closes on Escape and restores focus', async () => {
    const user = userEvent.setup();
    render(<Demo />);
    const trigger = screen.getByRole('button', { name: triggerName });
    await user.click(trigger);
    const dialog = await screen.findByRole(role, { name: title });
    await waitFor(() => expect(dialog).toContainElement(document.activeElement as HTMLElement));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole(role)).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('keeps Tab focus inside while open', async () => {
    const user = userEvent.setup();
    render(<Demo />);
    await user.click(screen.getByRole('button', { name: triggerName }));
    const dialog = await screen.findByRole(role);
    const trigger = screen.getByRole('button', { name: triggerName, hidden: true });
    // Base UI moves the initial focus inside, and wraps focus at the edges through its focus guards, with
    // requestAnimationFrame. Focus is therefore only guaranteed to be inside once that frame has run; a test
    // that tabs again before it does (a CI runner under load) tabs from the guard, which no human can do
    // within a frame. Each step waits for the settled state: focus inside the dialog, never on the trigger.
    const settledInside = () => {
      const el = document.activeElement as HTMLElement | null;
      if (!el || !dialog.contains(el) || el === trigger)
        throw new Error(`focus is not inside the dialog: ${describeElement(el)}`);
    };
    await waitFor(settledInside);
    for (let i = 0; i < 6; i++) {
      await user.tab();
      const el = document.activeElement as HTMLElement | null;
      // transient: the dialog itself, or one of Base UI's own focus guards waiting for its hand-off frame
      const transient =
        !!el && (dialog.contains(el) || el.hasAttribute('data-base-ui-focus-guard'));
      expect(transient, `focus escaped after Tab ${i + 1}: ${describeElement(el)}`).toBe(true);
      await waitFor(settledInside);
    }
  });

  it('has no axe violations in light and dark', async () => {
    const user = userEvent.setup();
    render(<Demo />);
    await user.click(screen.getByRole('button', { name: triggerName }));
    await screen.findByRole(role);
    for (const theme of ['light', 'dark'] as const) {
      setTheme(theme);
      await expectNoA11yViolations();
    }
  });
});

describe('Dialog close button', () => {
  it('is named by the caller-supplied label and closes the dialog', async () => {
    const user = userEvent.setup();
    render(<DialogDemo />);
    await user.click(screen.getByRole('button', { name: 'Open dialog' }));
    await user.click(await screen.findByRole('button', { name: 'Close dialog' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});

describe('AlertDialog', () => {
  it('does not close when the backdrop is clicked, only through its actions', async () => {
    const user = userEvent.setup();
    render(<AlertDemo />);
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    await screen.findByRole('alertdialog');
    await user.click(document.body);
    expect(screen.getByRole('alertdialog')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
  });
});

describe('DropdownMenu', () => {
  it('opens from the keyboard, moves with arrows, selects with Enter and restores focus', async () => {
    const user = userEvent.setup();
    const picked: string[] = [];
    render(
      <DropdownMenu>
        <DropdownMenuTrigger render={<Button />}>Actions</DropdownMenuTrigger>
        <DropdownMenuContent>
          <DropdownMenuItem onClick={() => picked.push('one')}>One</DropdownMenuItem>
          <DropdownMenuItem onClick={() => picked.push('two')}>Two</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>,
    );
    const trigger = screen.getByRole('button', { name: 'Actions' });
    trigger.focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('menu')).toBeInTheDocument();
    await user.keyboard('{ArrowDown}{ArrowDown}{Enter}');
    await waitFor(() => expect(picked.length).toBe(1));
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });
});

describe('Popover and Tooltip', () => {
  it('popover opens, labels its content and closes on Escape', async () => {
    const user = userEvent.setup();
    render(
      <Popover>
        <PopoverTrigger render={<Button />}>Info</PopoverTrigger>
        <PopoverContent aria-label="More information">Synthetic popover text</PopoverContent>
      </Popover>,
    );
    await user.click(screen.getByRole('button', { name: 'Info' }));
    expect(await screen.findByText('Synthetic popover text')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() =>
      expect(screen.queryByText('Synthetic popover text')).not.toBeInTheDocument(),
    );
  });

  it('tooltip shows on keyboard focus and hides on Escape', async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Tooltip>
          <TooltipTrigger render={<Button />}>Hover me</TooltipTrigger>
          <TooltipContent>Tip text</TooltipContent>
        </Tooltip>
      </TooltipProvider>,
    );
    await user.tab();
    expect(await screen.findByText('Tip text')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByText('Tip text')).not.toBeInTheDocument());
  });
});
