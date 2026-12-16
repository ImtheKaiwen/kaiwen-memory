import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  Button,
  ContextMenu,
  ContextMenuCheckboxItem,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger,
  Drawer,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerFooter,
  DrawerHeader,
  DrawerTitle,
  DrawerTrigger,
  Menubar,
  MenubarCheckboxItem,
  MenubarContent,
  MenubarItem,
  MenubarMenu,
  MenubarSeparator,
  MenubarShortcut,
  MenubarTrigger,
  NavigationMenu,
  NavigationMenuContent,
  NavigationMenuItem,
  NavigationMenuLink,
  NavigationMenuList,
  NavigationMenuTrigger,
  navigationMenuTriggerStyle,
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
  Sidebar,
  SidebarContent,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
} from '@kaiwen-technologies/ui';
import { HomeIcon, InboxIcon, SettingsIcon } from 'lucide-react';
import * as React from 'react';
import { Example, Section } from './Section';

export function NavigationSection({ deferred = false }: { deferred?: boolean }) {
  const { t } = useTranslation();
  const [showHidden, setShowHidden] = React.useState(false);
  return (
    <Section id="navigation" frame={false} deferred={deferred}>
      <Example slug="navigation-menu" name="Navigation Menu" className="min-h-44">
        <NavigationMenu aria-label={t('preview.gallery.navigation.menuLabel')}>
          <NavigationMenuList>
            <NavigationMenuItem>
              <NavigationMenuTrigger>
                {t('preview.gallery.navigation.menuGroup')}
              </NavigationMenuTrigger>
              <NavigationMenuContent>
                <ul className="grid w-60 gap-1">
                  <li>
                    <NavigationMenuLink href="#navigation">
                      {t('preview.gallery.navigation.menuLinkOne')}
                    </NavigationMenuLink>
                  </li>
                  <li>
                    <NavigationMenuLink href="#navigation">
                      {t('preview.gallery.navigation.menuLinkTwo')}
                    </NavigationMenuLink>
                  </li>
                </ul>
              </NavigationMenuContent>
            </NavigationMenuItem>
            <NavigationMenuItem>
              <NavigationMenuLink href="#navigation" className={navigationMenuTriggerStyle()}>
                {t('preview.gallery.navigation.menuPlain')}
              </NavigationMenuLink>
            </NavigationMenuItem>
          </NavigationMenuList>
        </NavigationMenu>
      </Example>
      <Example slug="menubar" name="Menubar">
        <Menubar aria-label={t('preview.gallery.navigation.menubar')}>
          <MenubarMenu>
            <MenubarTrigger>{t('preview.gallery.navigation.file')}</MenubarTrigger>
            <MenubarContent>
              <MenubarItem>
                {t('preview.gallery.navigation.new')} <MenubarShortcut>Ctrl+N</MenubarShortcut>
              </MenubarItem>
              <MenubarItem disabled>{t('preview.gallery.navigation.open')}</MenubarItem>
              <MenubarSeparator />
              <MenubarItem>{t('preview.gallery.navigation.print')}</MenubarItem>
            </MenubarContent>
          </MenubarMenu>
          <MenubarMenu>
            <MenubarTrigger>{t('preview.gallery.navigation.view')}</MenubarTrigger>
            <MenubarContent>
              <MenubarCheckboxItem checked={showHidden} onCheckedChange={setShowHidden}>
                {t('preview.gallery.navigation.showHidden')}
              </MenubarCheckboxItem>
            </MenubarContent>
          </MenubarMenu>
        </Menubar>
      </Example>
      <Example slug="context-menu" name="Context Menu">
        <ContextMenu>
          <ContextMenuTrigger className="flex h-32 w-full max-w-sm items-center justify-center rounded-md border border-dashed px-4 text-center text-sm">
            {t('preview.gallery.navigation.contextArea')}
          </ContextMenuTrigger>
          <ContextMenuContent className="w-52">
            <ContextMenuLabel>{t('preview.gallery.navigation.contextLabel')}</ContextMenuLabel>
            <ContextMenuItem>
              {t('preview.gallery.navigation.copy')}{' '}
              <ContextMenuShortcut>Ctrl+C</ContextMenuShortcut>
            </ContextMenuItem>
            <ContextMenuSub>
              <ContextMenuSubTrigger>{t('preview.gallery.navigation.more')}</ContextMenuSubTrigger>
              <ContextMenuSubContent>
                <ContextMenuItem>{t('preview.gallery.navigation.rename')}</ContextMenuItem>
              </ContextMenuSubContent>
            </ContextMenuSub>
            <ContextMenuSeparator />
            <ContextMenuCheckboxItem checked>
              {t('preview.gallery.navigation.pinned')}
            </ContextMenuCheckboxItem>
          </ContextMenuContent>
        </ContextMenu>
        <p className="text-sm text-muted-foreground">
          {t('preview.gallery.navigation.contextNote')}
        </p>
      </Example>
      <Example slug="sidebar" name="Sidebar">
        <div className="h-64 w-full overflow-hidden rounded-md border">
          <SidebarProvider className="min-h-0 h-full">
            <Sidebar
              collapsible="none"
              mobileTitle={t('preview.gallery.navigation.sidebarTitle')}
              mobileDescription={t('preview.gallery.navigation.sidebarDescription')}
              className="w-44 border-e"
            >
              <SidebarContent>
                <SidebarGroup>
                  <SidebarGroupLabel>
                    {t('preview.gallery.navigation.sidebarGroup')}
                  </SidebarGroupLabel>
                  <SidebarGroupContent>
                    <SidebarMenu>
                      <SidebarMenuItem>
                        <SidebarMenuButton isActive>
                          <HomeIcon aria-hidden="true" />
                          <span>{t('preview.gallery.navigation.sidebarHome')}</span>
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                      <SidebarMenuItem>
                        <SidebarMenuButton>
                          <InboxIcon aria-hidden="true" />
                          <span>{t('preview.gallery.navigation.sidebarInbox')}</span>
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                      <SidebarMenuItem>
                        <SidebarMenuButton>
                          <SettingsIcon aria-hidden="true" />
                          <span>{t('preview.gallery.navigation.sidebarSettings')}</span>
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                    </SidebarMenu>
                  </SidebarGroupContent>
                </SidebarGroup>
              </SidebarContent>
            </Sidebar>
            <div className="flex-1 p-4 text-sm text-muted-foreground">
              {t('preview.gallery.navigation.sidebarBody')}
            </div>
          </SidebarProvider>
        </div>
        <p className="text-sm text-muted-foreground">
          {t('preview.gallery.navigation.sidebarNote')}
        </p>
      </Example>
    </Section>
  );
}

export function PanelsSection({ deferred = false }: { deferred?: boolean }) {
  const { t } = useTranslation();
  return (
    <Section id="panels" frame={false} deferred={deferred}>
      <Example slug="resizable" name="Resizable">
        <ResizablePanelGroup
          orientation="horizontal"
          className="min-h-[200px] w-full max-w-md rounded-lg border"
        >
          <ResizablePanel defaultSize="50%">
            <div className="flex h-full items-center justify-center p-6 text-sm font-semibold">
              {t('preview.gallery.panels.one')}
            </div>
          </ResizablePanel>
          <ResizableHandle withHandle aria-label={t('preview.gallery.panels.handle')} />
          <ResizablePanel defaultSize="50%">
            <ResizablePanelGroup orientation="vertical">
              <ResizablePanel defaultSize="25%">
                <div className="flex h-full items-center justify-center p-6 text-sm font-semibold">
                  {t('preview.gallery.panels.two')}
                </div>
              </ResizablePanel>
              <ResizableHandle withHandle aria-label={t('preview.gallery.panels.handle')} />
              <ResizablePanel defaultSize="75%">
                <div className="flex h-full items-center justify-center p-6 text-sm font-semibold">
                  {t('preview.gallery.panels.three')}
                </div>
              </ResizablePanel>
            </ResizablePanelGroup>
          </ResizablePanel>
        </ResizablePanelGroup>
      </Example>
      <Example slug="drawer" name="Drawer">
        <Drawer>
          <DrawerTrigger render={<Button variant="outline" />}>
            {t('preview.gallery.panels.drawerOpen')}
          </DrawerTrigger>
          <DrawerContent>
            <DrawerHeader>
              <DrawerTitle>{t('preview.gallery.panels.drawerTitle')}</DrawerTitle>
              <DrawerDescription>{t('preview.gallery.panels.drawerDescription')}</DrawerDescription>
            </DrawerHeader>
            <DrawerFooter>
              <DrawerClose render={<Button variant="outline" />}>
                {t('preview.gallery.panels.drawerClose')}
              </DrawerClose>
            </DrawerFooter>
          </DrawerContent>
        </Drawer>
      </Example>
    </Section>
  );
}
