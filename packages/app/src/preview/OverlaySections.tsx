import { ChevronsUpDownIcon } from 'lucide-react';
import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  Button,
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
  ConfirmationDialog,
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
  Input,
  Label,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Progress,
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
  toast,
} from '@kaiwen-technologies/ui';
import * as React from 'react';
import { Section } from './Section';

export function OverlaysSection() {
  const { t } = useTranslation();
  const [confirmOpen, setConfirmOpen] = React.useState(false);
  const [typedOpen, setTypedOpen] = React.useState(false);
  const [message, setMessage] = React.useState('');
  return (
    <Section id="overlays" synthetic={false}>
      <div className="flex flex-wrap items-center gap-2">
        <Dialog>
          <DialogTrigger render={<Button variant="outline" />}>
            {t('preview.overlays.dialog')}
          </DialogTrigger>
          <DialogContent closeLabel={t('common.close')}>
            <DialogHeader>
              <DialogTitle>{t('preview.overlays.dialogTitle')}</DialogTitle>
              <DialogDescription>{t('preview.overlays.dialogDescription')}</DialogDescription>
            </DialogHeader>
            <div className="grid gap-2">
              <Label htmlFor="pv-dialog-name">{t('preview.overlays.dialogField')}</Label>
              <Input id="pv-dialog-name" />
            </div>
          </DialogContent>
        </Dialog>

        <Sheet>
          <SheetTrigger render={<Button variant="outline" />}>
            {t('preview.overlays.sheet')}
          </SheetTrigger>
          <SheetContent closeLabel={t('common.close')}>
            <SheetHeader>
              <SheetTitle>{t('preview.overlays.sheetTitle')}</SheetTitle>
              <SheetDescription>{t('preview.overlays.sheetDescription')}</SheetDescription>
            </SheetHeader>
            <div className="grid gap-2 px-4">
              <Label htmlFor="pv-sheet-name">{t('preview.overlays.dialogField')}</Label>
              <Input id="pv-sheet-name" />
            </div>
          </SheetContent>
        </Sheet>

        <Popover>
          <PopoverTrigger render={<Button variant="outline" />}>
            {t('preview.overlays.popover')}
          </PopoverTrigger>
          <PopoverContent aria-label={t('preview.overlays.popover')}>
            {t('preview.overlays.popoverBody')}
          </PopoverContent>
        </Popover>

        <Tooltip>
          <TooltipTrigger render={<Button variant="ghost" />}>
            {t('preview.overlays.tooltip')}
          </TooltipTrigger>
          <TooltipContent>{t('preview.overlays.tooltipBody')}</TooltipContent>
        </Tooltip>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <Button variant="destructive" onClick={() => setConfirmOpen(true)}>
          {t('preview.overlays.confirm')}
        </Button>
        <Button variant="destructive" onClick={() => setTypedOpen(true)}>
          {t('preview.overlays.typed')}
        </Button>
        <output className="text-sm text-muted-foreground">{message}</output>
      </div>

      <ConfirmationDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={t('preview.overlays.confirmTitle')}
        description={t('preview.overlays.confirmDescription')}
        confirmLabel={t('preview.overlays.confirmAction')}
        cancelLabel={t('common.cancel')}
        destructive
        onConfirm={() => setMessage(t('preview.overlays.confirmed'))}
      />
      <ConfirmationDialog
        open={typedOpen}
        onOpenChange={setTypedOpen}
        title={t('preview.overlays.typedTitle')}
        description={t('preview.overlays.typedDescription')}
        confirmLabel={t('preview.overlays.typedAction')}
        cancelLabel={t('common.cancel')}
        destructive
        typedConfirmation={{
          phrase: t('preview.overlays.typedPhrase'),
          label: t('preview.overlays.typedLabel'),
        }}
        onConfirm={() => setMessage(t('preview.overlays.confirmed'))}
      />
    </Section>
  );
}

export function MenusSection() {
  const { t } = useTranslation();
  return (
    <Section id="menus" synthetic={false}>
      <div>
        <DropdownMenu>
          <DropdownMenuTrigger render={<Button variant="outline" />}>
            {t('preview.menus.menu')}
          </DropdownMenuTrigger>
          <DropdownMenuContent>
            <DropdownMenuItem>{t('preview.menus.menuOne')}</DropdownMenuItem>
            <DropdownMenuItem>{t('preview.menus.menuTwo')}</DropdownMenuItem>
            <DropdownMenuItem>{t('preview.menus.menuThree')}</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <Tabs defaultValue="one">
        <TabsList aria-label={t('preview.menus.tabs')}>
          <TabsTrigger value="one">{t('preview.menus.tabOne')}</TabsTrigger>
          <TabsTrigger value="two">{t('preview.menus.tabTwo')}</TabsTrigger>
        </TabsList>
        <TabsContent value="one" className="py-2 text-sm">
          {t('preview.menus.tabOnePanel')}
        </TabsContent>
        <TabsContent value="two" className="py-2 text-sm">
          {t('preview.menus.tabTwoPanel')}
        </TabsContent>
      </Tabs>
      <Accordion>
        <AccordionItem value="one">
          <AccordionTrigger>{t('preview.menus.accordionOne')}</AccordionTrigger>
          <AccordionContent>{t('preview.menus.accordionOneBody')}</AccordionContent>
        </AccordionItem>
        <AccordionItem value="two">
          <AccordionTrigger>{t('preview.menus.accordionTwo')}</AccordionTrigger>
          <AccordionContent>{t('preview.menus.accordionTwoBody')}</AccordionContent>
        </AccordionItem>
      </Accordion>
      <Collapsible className="flex w-full max-w-sm flex-col gap-2">
        <div className="flex items-center justify-between gap-4">
          <h3 className="text-sm font-semibold">{t('preview.menus.collapsibleTitle')}</h3>
          <CollapsibleTrigger render={<Button variant="ghost" size="icon" className="size-8" />}>
            <ChevronsUpDownIcon aria-hidden="true" />
            <span className="sr-only">{t('preview.menus.collapsibleToggle')}</span>
          </CollapsibleTrigger>
        </div>
        <div className="rounded-md border px-4 py-2 font-mono text-sm">
          {t('preview.menus.collapsibleFirst')}
        </div>
        <CollapsibleContent className="flex flex-col gap-2">
          <div className="rounded-md border px-4 py-2 font-mono text-sm">
            {t('preview.menus.collapsibleSecond')}
          </div>
          <div className="rounded-md border px-4 py-2 font-mono text-sm">
            {t('preview.menus.collapsibleThird')}
          </div>
        </CollapsibleContent>
      </Collapsible>
    </Section>
  );
}

export function FeedbackSection() {
  const { t } = useTranslation();
  return (
    <Section id="feedback" synthetic={false}>
      <Progress value={64} aria-label={t('preview.feedback.progress')} />
      <div className="grid gap-2" aria-hidden="true">
        <Skeleton className="h-4 w-3/4" />
        <Skeleton className="h-4 w-1/2" />
      </div>
      <div>
        <Button
          variant="outline"
          onClick={() =>
            toast.add({
              title: t('preview.feedback.toastTitle'),
              description: t('preview.feedback.toastBody'),
              type: 'info',
            })
          }
        >
          {t('preview.feedback.toast')}
        </Button>
      </div>
    </Section>
  );
}
