import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  Badge,
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Checkbox,
  Input,
  Label,
  Pagination,
  PaginationContent,
  PaginationEllipsis,
  PaginationItem,
  PaginationNext,
  PaginationPrevious,
  Progress,
  RadioGroup,
  RadioGroupItem,
  ScrollArea,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Separator,
  Skeleton,
  Switch,
  Table,
  TableBody,
  TableCaption,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
  Toaster,
  toast,
} from '../src';

describe('form primitives', () => {
  it('button has an accessible name and activates with Enter and Space', async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(<Button onClick={onClick}>Save</Button>);
    await user.tab();
    expect(screen.getByRole('button', { name: 'Save' })).toHaveFocus();
    await user.keyboard('{Enter}');
    await user.keyboard(' ');
    expect(onClick).toHaveBeenCalledTimes(2);
  });

  it('input and textarea are named by their label', async () => {
    const user = userEvent.setup();
    render(
      <>
        <Label htmlFor="a">Title</Label>
        <Input id="a" />
        <Label htmlFor="b">Body</Label>
        <Textarea id="b" />
      </>,
    );
    await user.type(screen.getByRole('textbox', { name: 'Title' }), 'x');
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('x');
    expect(screen.getByRole('textbox', { name: 'Body' })).toBeInTheDocument();
  });

  it('checkbox toggles with Space and exposes its state', async () => {
    const user = userEvent.setup();
    render(<Checkbox aria-label="Accept" />);
    const box = screen.getByRole('checkbox', { name: 'Accept' });
    await user.tab();
    expect(box).toHaveFocus();
    await user.keyboard(' ');
    expect(box).toBeChecked();
    await user.keyboard(' ');
    expect(box).not.toBeChecked();
  });

  it('switch toggles with Space', async () => {
    const user = userEvent.setup();
    render(<Switch aria-label="Notifications" />);
    const sw = screen.getByRole('switch', { name: 'Notifications' });
    await user.tab();
    await user.keyboard(' ');
    expect(sw).toBeChecked();
  });

  it('radio group moves selection with the arrow keys', async () => {
    const user = userEvent.setup();
    render(
      <RadioGroup defaultValue="a" aria-label="Choice">
        <RadioGroupItem value="a" aria-label="Alpha" />
        <RadioGroupItem value="b" aria-label="Beta" />
      </RadioGroup>,
    );
    expect(screen.getByRole('radiogroup', { name: 'Choice' })).toBeInTheDocument();
    screen.getByRole('radio', { name: 'Alpha' }).focus();
    await user.keyboard('{ArrowDown}');
    await waitFor(() => expect(screen.getByRole('radio', { name: 'Beta' })).toBeChecked());
  });

  it('select opens a listbox of options and picks one with the keyboard', async () => {
    const user = userEvent.setup();
    render(
      <Select
        defaultValue="one"
        items={[
          { value: 'one', label: 'One' },
          { value: 'two', label: 'Two' },
        ]}
      >
        <SelectTrigger aria-label="Kind">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="one">One</SelectItem>
          <SelectItem value="two">Two</SelectItem>
        </SelectContent>
      </Select>,
    );
    const trigger = screen.getByRole('combobox', { name: 'Kind' });
    await user.click(trigger);
    const listbox = await screen.findByRole('listbox');
    expect(within(listbox).getAllByRole('option')).toHaveLength(2);
    await user.click(within(listbox).getByRole('option', { name: 'Two' }));
    await waitFor(() => expect(screen.queryByRole('listbox')).not.toBeInTheDocument());
    expect(trigger).toHaveTextContent('Two');
  });
});

describe('navigation and disclosure primitives', () => {
  it('tabs: arrow keys move between tabs and show the matching panel', async () => {
    const user = userEvent.setup();
    render(
      <Tabs defaultValue="a">
        <TabsList aria-label="Sections">
          <TabsTrigger value="a">First</TabsTrigger>
          <TabsTrigger value="b">Second</TabsTrigger>
        </TabsList>
        <TabsContent value="a">Panel A</TabsContent>
        <TabsContent value="b">Panel B</TabsContent>
      </Tabs>,
    );
    screen.getByRole('tab', { name: 'First' }).focus();
    expect(screen.getByRole('tab', { name: 'First' })).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowRight}{Enter}');
    await waitFor(() =>
      expect(screen.getByRole('tab', { name: 'Second' })).toHaveAttribute('aria-selected', 'true'),
    );
    expect(await screen.findByRole('tabpanel', { name: 'Second' })).toHaveTextContent('Panel B');
  });

  it('accordion expands and collapses with the keyboard (aria-expanded)', async () => {
    const user = userEvent.setup();
    render(
      <Accordion>
        <AccordionItem value="x">
          <AccordionTrigger>Question</AccordionTrigger>
          <AccordionContent>Answer</AccordionContent>
        </AccordionItem>
      </Accordion>,
    );
    const trigger = screen.getByRole('button', { name: 'Question' });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    await user.tab();
    await user.keyboard('{Enter}');
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    await user.keyboard('{Enter}');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
  });

  it('pagination requires caller-supplied names and renders a labelled navigation', () => {
    render(
      <Pagination aria-label="Pages">
        <PaginationContent>
          <PaginationItem>
            <PaginationPrevious href="#p" text="Previous" aria-label="Go to previous page" />
          </PaginationItem>
          <PaginationItem>
            <PaginationEllipsis label="More pages" />
          </PaginationItem>
          <PaginationItem>
            <PaginationNext href="#n" text="Next" aria-label="Go to next page" />
          </PaginationItem>
        </PaginationContent>
      </Pagination>,
    );
    const nav = screen.getByRole('navigation', { name: 'Pages' });
    expect(within(nav).getByRole('link', { name: 'Go to next page' })).toHaveAttribute(
      'href',
      '#n',
    );
    expect(within(nav).getByText('More pages')).toBeInTheDocument();
  });
});

describe('display primitives', () => {
  it('progress exposes value semantics', () => {
    render(<Progress value={40} aria-label="Indexing" />);
    expect(screen.getByRole('progressbar', { name: 'Indexing' })).toHaveAttribute(
      'aria-valuenow',
      '40',
    );
  });

  it('table keeps caption, header scope and cells', () => {
    render(
      <Table>
        <TableCaption>Synthetic table</TableCaption>
        <TableHeader>
          <TableRow>
            <TableHead>Name</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          <TableRow>
            <TableCell>Row</TableCell>
          </TableRow>
        </TableBody>
      </Table>,
    );
    expect(screen.getByRole('table', { name: 'Synthetic table' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: 'Name' })).toBeInTheDocument();
  });

  it('badge, card, separator, skeleton and scroll area render', () => {
    render(
      <>
        <Badge>New</Badge>
        <Card>
          <CardHeader>
            <CardTitle>Title</CardTitle>
          </CardHeader>
          <CardContent>Body</CardContent>
        </Card>
        <Separator />
        <Skeleton data-testid="sk" />
        <ScrollArea className="h-10">
          <div>Scrollable</div>
        </ScrollArea>
      </>,
    );
    expect(screen.getByText('New')).toBeInTheDocument();
    expect(screen.getByText('Scrollable')).toBeInTheDocument();
    expect(screen.getByTestId('sk')).toBeInTheDocument();
  });

  it('toast appears in a live region with a caller-supplied close label and can be dismissed', async () => {
    const user = userEvent.setup();
    render(<Toaster closeLabel="Dismiss notification" viewportLabel="Messages" />);
    toast.add({ title: 'Saved', description: 'Synthetic toast', type: 'success', timeout: 0 });
    expect(await screen.findByText('Saved')).toBeInTheDocument();
    // Base UI hides the close button from assistive technology until the toast viewport is expanded.
    await user.click(screen.getByLabelText('Dismiss notification'));
    expect(screen.getByRole('region', { name: 'Messages' })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('Saved')).not.toBeInTheDocument());
  });
});
