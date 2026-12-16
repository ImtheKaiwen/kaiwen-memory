import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ColumnDef } from '@tanstack/react-table';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  Accordion,
  Alert,
  AlertDescription,
  AlertTitle,
  ButtonGroup,
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
  Kbd,
  Spinner,
  ToggleGroup,
  ToggleGroupItem,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
  Badge,
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Checkbox,
  CommandPalette,
  ConfirmationDialog,
  DataTable,
  DisconnectedState,
  EmptyState,
  ErrorState,
  FilterBar,
  FormField,
  Input,
  Label,
  LoadingState,
  PermissionDeniedState,
  Progress,
  RadioGroup,
  RadioGroupItem,
  ReadOnlyState,
  SearchInput,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  StatusIndicator,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
  VirtualList,
} from '../src';
import { expectNoA11yViolations, setTheme } from './axe';

beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(200);
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(300);
});

const columns: ColumnDef<{ id: string; name: string }, unknown>[] = [
  { accessorKey: 'name', header: 'Name' },
];

function Gallery() {
  return (
    <main>
      <h1>Gallery</h1>
      <h2>Components</h2>
      <Button>Primary</Button>
      <Button variant="destructive">Destructive</Button>
      <Badge>Badge</Badge>
      <Card>
        <CardHeader>
          <CardTitle>Card title</CardTitle>
        </CardHeader>
        <CardContent>Content</CardContent>
      </Card>
      <FormField label="Name" description="Help" error="Required" required requiredLabel="required">
        {(c) => <Input {...c} />}
      </FormField>
      <Label htmlFor="ta">Notes</Label>
      <Textarea id="ta" />
      <Checkbox aria-label="Accept" />
      <Switch aria-label="Enable" />
      <RadioGroup aria-label="Choice" defaultValue="a">
        <RadioGroupItem value="a" aria-label="Alpha" />
        <RadioGroupItem value="b" aria-label="Beta" />
      </RadioGroup>
      <Select defaultValue="one" items={[{ value: 'one', label: 'One' }]}>
        <SelectTrigger aria-label="Kind">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="one">One</SelectItem>
        </SelectContent>
      </Select>
      <Tabs defaultValue="a">
        <TabsList aria-label="Sections">
          <TabsTrigger value="a">First</TabsTrigger>
          <TabsTrigger value="b">Second</TabsTrigger>
        </TabsList>
        <TabsContent value="a">Panel A</TabsContent>
        <TabsContent value="b">Panel B</TabsContent>
      </Tabs>
      <Accordion>
        <AccordionItem value="x">
          <AccordionTrigger>Question</AccordionTrigger>
          <AccordionContent>Answer</AccordionContent>
        </AccordionItem>
      </Accordion>
      <Collapsible defaultOpen>
        <CollapsibleTrigger>Details</CollapsibleTrigger>
        <CollapsibleContent>Detail text</CollapsibleContent>
      </Collapsible>
      <Progress value={30} aria-label="Progress" />
      <SearchInput label="Search" clearLabel="Clear" value="abc" onValueChange={() => {}} />
      <FilterBar label="Filters" resetLabel="Reset" activeCount={1} onReset={() => {}}>
        <Button variant="outline">Filter</Button>
      </FilterBar>
      <Alert variant="destructive">
        <AlertTitle>Alert title</AlertTitle>
        <AlertDescription>Alert description</AlertDescription>
      </Alert>
      <ButtonGroup aria-label="Actions">
        <Button variant="outline">One</Button>
        <Button variant="outline">Two</Button>
      </ButtonGroup>
      <ToggleGroup aria-label="View" defaultValue={['list']}>
        <ToggleGroupItem value="list" aria-label="List">
          L
        </ToggleGroupItem>
        <ToggleGroupItem value="grid" aria-label="Grid">
          G
        </ToggleGroupItem>
      </ToggleGroup>
      <InputGroup>
        <InputGroupAddon>@</InputGroupAddon>
        <InputGroupInput aria-label="Handle" />
      </InputGroup>
      <Kbd>Ctrl</Kbd>
      <Spinner aria-label="Working" />
      <LoadingState label="Loading spinner" variant="spinner" />
      <StatusIndicator status="success" label="Healthy" />
      <StatusIndicator status="danger" label="Failed" />
      <EmptyState title="Empty" description="Nothing yet" />
      <LoadingState label="Loading" />
      <ErrorState
        title="Error"
        description="Failed"
        code="INTERNAL"
        retryLabel="Retry"
        onRetry={() => {}}
      />
      <PermissionDeniedState title="Denied" />
      <DisconnectedState title="Unavailable" retryLabel="Retry" onRetry={() => {}} />
      <ReadOnlyState title="Read only" />
      <DataTable
        columns={columns}
        data={[{ id: '1', name: 'Alpha' }]}
        getRowId={(r) => r.id}
        labels={{
          caption: 'Rows',
          previous: 'Previous',
          next: 'Next',
          pageSummary: 'Page 1 of 2',
          loading: 'Loading',
          empty: 'None',
          paginationLabel: 'Pages',
        }}
        pagination={{ pageIndex: 0, pageSize: 1, pageCount: 2, onPageChange: () => {} }}
      />
      <VirtualList
        label="Rows list"
        count={10_000}
        estimateSize={32}
        height={200}
        renderItem={(i) => <span>Row {i}</span>}
      />
    </main>
  );
}

describe.each(['light', 'dark'] as const)('automated accessibility (axe), %s theme', (theme) => {
  it('static components have no violations', async () => {
    setTheme(theme);
    const { container } = render(<Gallery />);
    await expectNoA11yViolations(container);
  });

  it('open select listbox has no violations', async () => {
    setTheme(theme);
    const user = userEvent.setup();
    render(<Gallery />);
    await user.click(screen.getByRole('combobox', { name: 'Kind' }));
    await screen.findByRole('listbox');
    await expectNoA11yViolations();
  });

  it('confirmation dialog (typed) has no violations', async () => {
    setTheme(theme);
    render(
      <ConfirmationDialog
        open
        onOpenChange={() => {}}
        title="Redact"
        description="Irreversible"
        confirmLabel="Redact"
        cancelLabel="Cancel"
        destructive
        typedConfirmation={{ phrase: 'REDACT', label: 'Type REDACT' }}
        onConfirm={() => {}}
      />,
    );
    await screen.findByRole('alertdialog');
    await expectNoA11yViolations();
  });

  it('command palette has no violations', async () => {
    setTheme(theme);
    render(
      <CommandPalette
        open
        onOpenChange={() => {}}
        items={[
          { id: 'a', label: 'Alpha', group: 'G' },
          { id: 'b', label: 'Beta', group: 'G' },
        ]}
        onSelect={() => {}}
        title="Palette"
        description="Search"
        searchLabel="Search"
        emptyText="None"
        resultsText={(n) => `${n} results`}
      />,
    );
    await screen.findByRole('combobox');
    expect(screen.getAllByRole('option')).toHaveLength(2);
    await expectNoA11yViolations();
  });
});
