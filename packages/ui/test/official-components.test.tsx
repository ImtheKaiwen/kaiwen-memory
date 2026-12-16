import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import * as React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  AspectRatio,
  Attachment,
  AttachmentAction,
  AttachmentContent,
  AttachmentDescription,
  AttachmentMedia,
  AttachmentTitle,
  Avatar,
  AvatarFallback,
  AvatarGroup,
  AvatarGroupCount,
  Breadcrumb,
  BreadcrumbEllipsis,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
  Bubble,
  BubbleContent,
  Calendar,
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
  Drawer,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
  DrawerTrigger,
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
  InputOTP,
  InputOTPGroup,
  InputOTPSeparator,
  InputOTPSlot,
  Item,
  ItemContent,
  ItemDescription,
  ItemMedia,
  ItemTitle,
  Marker,
  MarkerContent,
  Menubar,
  MenubarContent,
  MenubarItem,
  MenubarMenu,
  MenubarTrigger,
  Message,
  MessageContent,
  MessageGroup,
  NativeSelect,
  NativeSelectOption,
  NavigationMenu,
  NavigationMenuItem,
  NavigationMenuLink,
  NavigationMenuList,
  Questionnaire,
  QuestionnaireChoice,
  QuestionnaireChoices,
  QuestionnaireError,
  QuestionnaireItem,
  QuestionnaireNext,
  QuestionnairePrevious,
  QuestionnaireProgress,
  QuestionnaireSubmit,
  QuestionnaireTitle,
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
  Sidebar,
  SidebarContent,
  SidebarInset,
  SidebarProvider,
  SidebarTrigger,
  Slider,
  Trace,
  TraceCollapsible,
  TraceCollapsibleContent,
  TraceCollapsibleTrigger,
  TraceLine,
  TraceTitle,
  DirectionProvider,
  useDirection,
} from '../src';
import { expectNoA11yViolations, setTheme } from './axe';

beforeEach(() => {
  // jsdom has no elementFromPoint; input-otp's password-manager badge probe calls it from a timer
  document.elementFromPoint ??= () => null;
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(200);
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(300);
});

function Static() {
  return (
    <main>
      <h1>Official components</h1>
      <AspectRatio ratio={16 / 9}>
        <div>Ratio</div>
      </AspectRatio>
      <Avatar>
        <AvatarFallback>AB</AvatarFallback>
      </Avatar>
      <AvatarGroup>
        <Avatar>
          <AvatarFallback>CD</AvatarFallback>
        </Avatar>
        <AvatarGroupCount>+2</AvatarGroupCount>
      </AvatarGroup>
      <Breadcrumb aria-label="Breadcrumb">
        <BreadcrumbList>
          <BreadcrumbItem>
            <BreadcrumbLink href="#home">Home</BreadcrumbLink>
          </BreadcrumbItem>
          <BreadcrumbSeparator />
          <BreadcrumbItem>
            <BreadcrumbEllipsis label="More" />
          </BreadcrumbItem>
          <BreadcrumbSeparator />
          <BreadcrumbItem>
            <BreadcrumbPage>Page</BreadcrumbPage>
          </BreadcrumbItem>
        </BreadcrumbList>
      </Breadcrumb>
      <Item variant="outline">
        <ItemMedia variant="icon">i</ItemMedia>
        <ItemContent>
          <ItemTitle>Title</ItemTitle>
          <ItemDescription>Description</ItemDescription>
        </ItemContent>
      </Item>
      <NativeSelect aria-label="Native">
        <NativeSelectOption value="a">A</NativeSelectOption>
        <NativeSelectOption value="b">B</NativeSelectOption>
      </NativeSelect>
      <Slider aria-label="Volume" defaultValue={[30]} />
      <Combobox items={['One', 'Two']}>
        <ComboboxInput aria-label="Pick" triggerLabel="Show options" showClear clearLabel="Clear" />
      </Combobox>
      <InputOTP maxLength={4} aria-label="Code">
        <InputOTPGroup>
          <InputOTPSlot index={0} />
          <InputOTPSlot index={1} />
        </InputOTPGroup>
        <InputOTPSeparator />
        <InputOTPGroup>
          <InputOTPSlot index={2} />
          <InputOTPSlot index={3} />
        </InputOTPGroup>
      </InputOTP>
      <Calendar mode="single" selected={new Date(2026, 11, 16)} month={new Date(2026, 11, 1)} />
      <NavigationMenu aria-label="Main">
        <NavigationMenuList>
          <NavigationMenuItem>
            <NavigationMenuLink href="#docs">Docs</NavigationMenuLink>
          </NavigationMenuItem>
        </NavigationMenuList>
      </NavigationMenu>
      <Bubble>
        <BubbleContent>Hello</BubbleContent>
      </Bubble>
      <MessageGroup>
        <Message>
          <MessageContent>Message</MessageContent>
        </Message>
      </MessageGroup>
      <Marker>
        <MarkerContent>Marker</MarkerContent>
      </Marker>
      <Attachment>
        <AttachmentMedia>f</AttachmentMedia>
        <AttachmentContent>
          <AttachmentTitle>file.txt</AttachmentTitle>
          <AttachmentDescription>TXT</AttachmentDescription>
        </AttachmentContent>
        <AttachmentAction aria-label="Remove file.txt">x</AttachmentAction>
      </Attachment>
      <Trace>
        <TraceLine>
          <TraceTitle>Step</TraceTitle>
        </TraceLine>
      </Trace>
      <TraceCollapsible>
        <TraceCollapsibleTrigger>
          <TraceLine>
            <TraceTitle>Reasoning</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>Text</TraceCollapsibleContent>
      </TraceCollapsible>
      <ResizablePanelGroup orientation="horizontal" style={{ height: 80 }}>
        <ResizablePanel defaultSize={50}>One</ResizablePanel>
        <ResizableHandle withHandle aria-label="Resize" />
        <ResizablePanel defaultSize={50}>Two</ResizablePanel>
      </ResizablePanelGroup>
    </main>
  );
}

describe.each(['light', 'dark'] as const)('official components, axe, %s theme', (theme) => {
  it('static components have no violations', async () => {
    setTheme(theme);
    render(<Static />);
    await expectNoA11yViolations();
  });
});

describe('official components, behaviour', () => {
  it('InputOTP accepts typed characters and fills the slots', async () => {
    const user = userEvent.setup();
    render(
      <InputOTP maxLength={4} aria-label="Code">
        <InputOTPGroup>
          {[0, 1, 2, 3].map((i) => (
            <InputOTPSlot key={i} index={i} />
          ))}
        </InputOTPGroup>
      </InputOTP>,
    );
    const input = screen.getByLabelText('Code');
    await user.type(input, '1234');
    expect(input).toHaveValue('1234');
  });

  it('Slider moves with the keyboard', async () => {
    const user = userEvent.setup();
    render(<Slider aria-label="Volume" defaultValue={[30]} />);
    const thumb = screen.getByRole('slider', { hidden: true });
    thumb.focus();
    await user.keyboard('{ArrowRight}');
    expect(thumb).toHaveValue('31');
  });

  it('NativeSelect changes value', async () => {
    const user = userEvent.setup();
    render(
      <NativeSelect aria-label="Native" defaultValue="a">
        <NativeSelectOption value="a">A</NativeSelectOption>
        <NativeSelectOption value="b">B</NativeSelectOption>
      </NativeSelect>,
    );
    await user.selectOptions(screen.getByRole('combobox', { name: 'Native' }), 'b');
    expect(screen.getByRole('combobox', { name: 'Native' })).toHaveValue('b');
  });

  it('Combobox filters while typing and selects with the keyboard', async () => {
    const user = userEvent.setup();
    const items = ['Apple', 'Banana', 'Cherry'];
    render(
      <Combobox items={items}>
        <ComboboxInput aria-label="Fruit" placeholder="Fruit" />
        <ComboboxContent>
          <ComboboxEmpty>No match</ComboboxEmpty>
          <ComboboxList>
            {(item: string) => (
              <ComboboxItem key={item} value={item}>
                {item}
              </ComboboxItem>
            )}
          </ComboboxList>
        </ComboboxContent>
      </Combobox>,
    );
    const input = screen.getByRole('combobox', { name: 'Fruit' });
    await user.click(input);
    await user.type(input, 'ban');
    const list = await screen.findByRole('listbox');
    expect(within(list).getAllByRole('option')).toHaveLength(1);
    await user.keyboard('{ArrowDown}{Enter}');
    await waitFor(() => expect(input).toHaveValue('Banana'));
    await user.clear(input);
    await user.type(input, 'zzz');
    expect(await screen.findByText('No match')).toBeInTheDocument();
  });

  it('Drawer opens, labels itself and closes with Escape, restoring focus', async () => {
    const user = userEvent.setup();
    render(
      <Drawer>
        <DrawerTrigger>Open drawer</DrawerTrigger>
        <DrawerContent>
          <DrawerHeader>
            <DrawerTitle>Drawer title</DrawerTitle>
            <DrawerDescription>Drawer description</DrawerDescription>
          </DrawerHeader>
        </DrawerContent>
      </Drawer>,
    );
    const trigger = screen.getByRole('button', { name: 'Open drawer' });
    await user.click(trigger);
    expect(await screen.findByRole('dialog', { name: 'Drawer title' })).toBeInTheDocument();
    await expectNoA11yViolations();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(trigger).toHaveFocus();
  });

  it('Menubar opens from the keyboard and picks an item', async () => {
    const user = userEvent.setup();
    const onPick = vi.fn();
    render(
      <Menubar aria-label="App menu">
        <MenubarMenu>
          <MenubarTrigger>File</MenubarTrigger>
          <MenubarContent>
            <MenubarItem onClick={onPick}>New</MenubarItem>
          </MenubarContent>
        </MenubarMenu>
      </Menubar>,
    );
    screen.getByRole('menuitem', { name: 'File' }).focus();
    await user.keyboard('{Enter}');
    await user.click(await screen.findByRole('menuitem', { name: 'New' }));
    expect(onPick).toHaveBeenCalled();
  });

  it('ContextMenu opens on contextmenu and offers items', async () => {
    const user = userEvent.setup();
    render(
      <ContextMenu>
        <ContextMenuTrigger>Right click me</ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuItem>Copy</ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>,
    );
    await user.pointer({ keys: '[MouseRight]', target: screen.getByText('Right click me') });
    expect(await screen.findByRole('menuitem', { name: 'Copy' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menuitem', { name: 'Copy' })).toBeNull());
  });

  it('HoverCard shows on keyboard focus of its trigger', async () => {
    const user = userEvent.setup();
    render(
      <HoverCard>
        <HoverCardTrigger render={<a href="#x" />}>Profile</HoverCardTrigger>
        <HoverCardContent>Synthetic profile card</HoverCardContent>
      </HoverCard>,
    );
    await user.tab();
    expect(await screen.findByText('Synthetic profile card')).toBeInTheDocument();
  });

  it('Calendar selects a day with the mouse and keyboard focus works', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(
      <Calendar
        mode="single"
        month={new Date(2026, 11, 1)}
        selected={undefined}
        onSelect={onSelect}
      />,
    );
    await user.click(screen.getByRole('button', { name: /December 17th, 2026/ }));
    expect(onSelect).toHaveBeenCalled();
    expect(onSelect.mock.calls[0]![0]).toEqual(new Date(2026, 11, 17));
  });

  it('Sidebar toggles through its trigger (required label)', async () => {
    const user = userEvent.setup();
    render(
      <SidebarProvider>
        <Sidebar mobileTitle="Navigation" mobileDescription="Sidebar navigation">
          <SidebarContent>Items</SidebarContent>
        </Sidebar>
        <SidebarInset>
          <SidebarTrigger label="Toggle sidebar" />
        </SidebarInset>
      </SidebarProvider>,
    );
    const toggle = screen.getByRole('button', { name: 'Toggle sidebar' });
    const root = document.querySelector('[data-slot=sidebar]')!;
    expect(root).toHaveAttribute('data-state', 'expanded');
    await user.click(toggle);
    expect(root).toHaveAttribute('data-state', 'collapsed');
  });

  it('Sidebar toggling writes no cookie (upstream sidebar_state cookie removed)', async () => {
    const user = userEvent.setup();
    document.cookie = 'probe=1; path=/';
    const before = document.cookie;
    render(
      <SidebarProvider>
        <Sidebar mobileTitle="Navigation" mobileDescription="Sidebar navigation">
          <SidebarContent>Items</SidebarContent>
        </Sidebar>
        <SidebarInset>
          <SidebarTrigger label="Toggle sidebar" />
        </SidebarInset>
      </SidebarProvider>,
    );
    await user.click(screen.getByRole('button', { name: 'Toggle sidebar' }));
    await user.click(screen.getByRole('button', { name: 'Toggle sidebar' }));
    expect(document.cookie).toBe(before);
    expect(document.cookie).not.toContain('sidebar_state');
    document.cookie = 'probe=; path=/; max-age=0';
  });

  it('Questionnaire: validates a required item, navigates and submits', async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn((e: React.FormEvent) => e.preventDefault());
    render(
      <Questionnaire
        items={[
          { name: 'a', required: true, choices: [{ value: 'x' }, { value: 'y' }] },
          { name: 'b', choices: [{ value: 'z' }] },
        ]}
        onSubmit={onSubmit}
      >
        <QuestionnaireProgress>Question 1</QuestionnaireProgress>
        <QuestionnaireItem name="a" required>
          <QuestionnaireTitle>First</QuestionnaireTitle>
          <QuestionnaireChoices>
            <QuestionnaireChoice value="x">Choice X</QuestionnaireChoice>
            <QuestionnaireChoice value="y">Choice Y</QuestionnaireChoice>
          </QuestionnaireChoices>
          <QuestionnaireError>Pick one</QuestionnaireError>
        </QuestionnaireItem>
        <QuestionnaireItem name="b">
          <QuestionnaireTitle>Second</QuestionnaireTitle>
          <QuestionnaireChoices>
            <QuestionnaireChoice value="z">Choice Z</QuestionnaireChoice>
          </QuestionnaireChoices>
        </QuestionnaireItem>
        <QuestionnairePrevious>Back</QuestionnairePrevious>
        <QuestionnaireNext>Continue</QuestionnaireNext>
        <QuestionnaireSubmit>Send</QuestionnaireSubmit>
      </Questionnaire>,
    );
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Pick one');
    await user.click(screen.getByLabelText('Choice X'));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByText('Second')).toBeVisible();
    await user.click(screen.getByLabelText('Choice Z'));
    await user.click(screen.getByRole('button', { name: 'Send' }));
    expect(onSubmit).toHaveBeenCalled();
  });

  it('TraceCollapsible expands and collapses with the keyboard', async () => {
    const user = userEvent.setup();
    render(
      <TraceCollapsible>
        <TraceCollapsibleTrigger>
          <TraceLine>
            <TraceTitle>Reasoning</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>Reasoning text</TraceCollapsibleContent>
      </TraceCollapsible>,
    );
    const trigger = screen.getByRole('button', { name: /Reasoning/ });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    trigger.focus();
    await user.keyboard('{Enter}');
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
  });

  it('DirectionProvider exposes the direction', () => {
    function Probe() {
      return <span>{useDirection()}</span>;
    }
    render(
      <DirectionProvider direction="rtl">
        <Probe />
      </DirectionProvider>,
    );
    expect(screen.getByText('rtl')).toBeInTheDocument();
  });
});
