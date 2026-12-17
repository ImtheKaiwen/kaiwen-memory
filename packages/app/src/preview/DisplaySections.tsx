import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  AspectRatio,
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
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Carousel,
  CarouselContent,
  CarouselItem,
  CarouselNext,
  CarouselPrevious,
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemGroup,
  ItemMedia,
  ItemTitle,
  ScrollArea,
  Separator,
} from '@kaiwen-technologies/ui';
import { FileTextIcon, InboxIcon } from 'lucide-react';
import * as React from 'react';
import { Example, Section } from './Section';

const SLIDES = [1, 2, 3, 4, 5];

function TypographyExample() {
  const { t } = useTranslation();
  return (
    <div>
      <h1 className="scroll-m-20 text-4xl font-extrabold tracking-tight text-balance">
        {t('preview.gallery.typography.h1')}
      </h1>
      <p className="text-xl leading-7 text-muted-foreground [&:not(:first-child)]:mt-6">
        {t('preview.gallery.typography.lead')}
      </p>
      <h2 className="mt-10 scroll-m-20 border-b pb-2 text-3xl font-semibold tracking-tight transition-colors first:mt-0">
        {t('preview.gallery.typography.h2')}
      </h2>
      <p className="leading-7 [&:not(:first-child)]:mt-6">{t('preview.gallery.typography.p')}</p>
      <blockquote className="mt-6 border-s-2 ps-6 italic">
        {t('preview.gallery.typography.quote')}
      </blockquote>
      <h3 className="mt-8 scroll-m-20 text-2xl font-semibold tracking-tight">
        {t('preview.gallery.typography.h3')}
      </h3>
      <ul className="my-6 ms-6 list-disc [&>li]:mt-2">
        <li>{t('preview.gallery.typography.li1')}</li>
        <li>{t('preview.gallery.typography.li2')}</li>
      </ul>
      <div className="my-6 w-full overflow-y-auto">
        <table className="w-full">
          <thead>
            <tr className="m-0 border-t p-0 even:bg-muted">
              <th className="border px-4 py-2 text-start font-bold">
                {t('preview.gallery.typography.th1')}
              </th>
              <th className="border px-4 py-2 text-start font-bold">
                {t('preview.gallery.typography.th2')}
              </th>
            </tr>
          </thead>
          <tbody>
            <tr className="m-0 border-t p-0 even:bg-muted">
              <td className="border px-4 py-2 text-start">{t('preview.gallery.typography.td1')}</td>
              <td className="border px-4 py-2 text-start">{t('preview.gallery.typography.td2')}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <p className="leading-7">
        <code className="relative rounded bg-muted px-[0.3rem] py-[0.2rem] font-mono text-sm font-semibold">
          {'@kaiwen-technologies/ui'}
        </code>
      </p>
      <div className="mt-6 text-lg font-semibold">{t('preview.gallery.typography.large')}</div>
      <small className="text-sm leading-none font-medium">
        {t('preview.gallery.typography.small')}
      </small>
      <p className="text-sm text-muted-foreground">{t('preview.gallery.typography.muted')}</p>
    </div>
  );
}

export function DisplaySection({ deferred = false }: { deferred?: boolean }) {
  const { t } = useTranslation();
  return (
    <Section id="display" frame={false} deferred={deferred}>
      <Example slug="card" name="Card">
        <Card className="w-full max-w-sm">
          <CardHeader>
            <CardTitle>{t('preview.gallery.display.cardTitle')}</CardTitle>
            <CardDescription>{t('preview.gallery.display.cardDescription')}</CardDescription>
          </CardHeader>
          <CardContent>{t('preview.gallery.display.cardBody')}</CardContent>
        </Card>
      </Example>
      <Example slug="avatar" name="Avatar">
        <div className="flex flex-wrap items-center gap-4">
          <Avatar size="sm">
            <AvatarFallback>SM</AvatarFallback>
          </Avatar>
          <Avatar>
            <AvatarFallback>KM</AvatarFallback>
          </Avatar>
          <Avatar size="lg">
            <AvatarFallback>LG</AvatarFallback>
          </Avatar>
          <AvatarGroup>
            <Avatar>
              <AvatarFallback>AB</AvatarFallback>
            </Avatar>
            <Avatar>
              <AvatarFallback>CD</AvatarFallback>
            </Avatar>
            <AvatarGroupCount>+3</AvatarGroupCount>
          </AvatarGroup>
        </div>
      </Example>
      <Example slug="aspect-ratio" name="Aspect Ratio">
        <div className="w-full max-w-sm">
          <AspectRatio ratio={16 / 9} className="rounded-lg bg-muted">
            <div className="flex size-full items-center justify-center text-sm text-muted-foreground">
              {t('preview.gallery.display.ratio')}
            </div>
          </AspectRatio>
        </div>
      </Example>
      <Example slug="item" name="Item">
        <ItemGroup className="max-w-md">
          <Item variant="outline" role="listitem">
            <ItemMedia variant="icon">
              <FileTextIcon aria-hidden="true" />
            </ItemMedia>
            <ItemContent>
              <ItemTitle>{t('preview.gallery.display.itemTitle')}</ItemTitle>
              <ItemDescription>{t('preview.gallery.display.itemDescription')}</ItemDescription>
            </ItemContent>
            <ItemActions>
              <Button variant="outline" size="sm">
                {t('preview.gallery.display.itemAction')}
              </Button>
            </ItemActions>
          </Item>
          <Item variant="muted" size="sm" role="listitem">
            <ItemMedia variant="icon">
              <InboxIcon aria-hidden="true" />
            </ItemMedia>
            <ItemContent>
              <ItemTitle>{t('preview.gallery.display.itemTitleTwo')}</ItemTitle>
            </ItemContent>
          </Item>
        </ItemGroup>
      </Example>
      <Example slug="breadcrumb" name="Breadcrumb">
        <Breadcrumb aria-label={t('preview.gallery.display.breadcrumb')}>
          <BreadcrumbList>
            <BreadcrumbItem>
              <BreadcrumbLink href="#display">
                {t('preview.gallery.display.crumbHome')}
              </BreadcrumbLink>
            </BreadcrumbItem>
            <BreadcrumbSeparator />
            <BreadcrumbItem>
              <BreadcrumbEllipsis label={t('preview.gallery.display.crumbMore')} />
            </BreadcrumbItem>
            <BreadcrumbSeparator />
            <BreadcrumbItem>
              <BreadcrumbLink href="#display">
                {t('preview.gallery.display.crumbSection')}
              </BreadcrumbLink>
            </BreadcrumbItem>
            <BreadcrumbSeparator />
            <BreadcrumbItem>
              <BreadcrumbPage>{t('preview.gallery.display.crumbPage')}</BreadcrumbPage>
            </BreadcrumbItem>
          </BreadcrumbList>
        </Breadcrumb>
      </Example>
      <Example slug="carousel" name="Carousel">
        <div className="w-full px-12">
          <Carousel
            className="mx-auto w-full max-w-xs"
            aria-label={t('preview.gallery.display.carousel')}
          >
            <CarouselContent>
              {SLIDES.map((n) => (
                <CarouselItem key={n}>
                  <div className="flex aspect-square items-center justify-center rounded-lg border p-6 text-3xl font-semibold">
                    {n}
                  </div>
                </CarouselItem>
              ))}
            </CarouselContent>
            <CarouselPrevious label={t('preview.gallery.display.previousSlide')} />
            <CarouselNext label={t('preview.gallery.display.nextSlide')} />
          </Carousel>
        </div>
      </Example>
      <Example slug="hover-card" name="Hover Card">
        <HoverCard>
          <HoverCardTrigger
            render={<Button variant="link" className="px-0" />}
            delay={100}
            closeDelay={100}
          >
            {t('preview.gallery.display.hoverTrigger')}
          </HoverCardTrigger>
          <HoverCardContent className="w-72">
            <div className="flex gap-3">
              <Avatar>
                <AvatarFallback>SY</AvatarFallback>
              </Avatar>
              <div className="grid gap-1">
                <h4 className="text-sm font-semibold">{t('preview.gallery.display.hoverTitle')}</h4>
                <p className="text-sm">{t('preview.gallery.display.hoverBody')}</p>
              </div>
            </div>
          </HoverCardContent>
        </HoverCard>
      </Example>
      <Example slug="scroll-area" name="Scroll Area">
        <ScrollArea className="h-40 w-full max-w-xs rounded-md border">
          <div className="p-4">
            <h4 className="mb-3 text-sm font-medium">{t('preview.gallery.display.scrollTitle')}</h4>
            {Array.from({ length: 20 }, (_, i) => (
              <React.Fragment key={i}>
                <div className="text-sm">
                  {t('preview.gallery.display.scrollRow', { n: i + 1 })}
                </div>
                <Separator className="my-2" />
              </React.Fragment>
            ))}
          </div>
        </ScrollArea>
      </Example>
      <Example slug="typography" name="Typography">
        <TypographyExample />
      </Example>
    </Section>
  );
}
