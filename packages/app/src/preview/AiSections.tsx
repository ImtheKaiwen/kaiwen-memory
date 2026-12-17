import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  Attachment,
  AttachmentAction,
  AttachmentActions,
  AttachmentContent,
  AttachmentDescription,
  AttachmentGroup,
  AttachmentMedia,
  AttachmentTitle,
  Avatar,
  AvatarFallback,
  Bubble,
  BubbleContent,
  BubbleGroup,
  Button,
  Marker,
  MarkerContent,
  MarkerIcon,
  Message,
  MessageAvatar,
  MessageContent,
  MessageFooter,
  MessageGroup,
  MessageHeader,
  MessageScroller,
  MessageScrollerButton,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerViewport,
  Questionnaire,
  QuestionnaireChoice,
  QuestionnaireChoiceDescription,
  QuestionnaireChoices,
  QuestionnaireDescription,
  QuestionnaireError,
  QuestionnaireItem,
  QuestionnaireNext,
  QuestionnairePrevious,
  QuestionnaireProgress,
  QuestionnaireSkip,
  QuestionnaireSubmit,
  QuestionnaireTitle,
  Spinner,
  Trace,
  TraceCollapsible,
  TraceCollapsibleContent,
  TraceCollapsibleTrigger,
  TraceDescription,
  TraceIcon,
  TraceLine,
  TraceTitle,
} from '@kaiwen-technologies/ui';
import { FileTextIcon, SearchIcon, XIcon } from 'lucide-react';
import * as React from 'react';
import { Example, Section } from './Section';

const BUBBLE_VARIANTS = [
  'default',
  'secondary',
  'muted',
  'tinted',
  'outline',
  'destructive',
  'ghost',
] as const;

const QUESTIONS = [
  { name: 'topic', required: true, choices: [{ value: 'one' }, { value: 'two' }] },
  { name: 'timing', choices: [{ value: 'soon' }, { value: 'later' }] },
] as const;

function QuestionnaireExample() {
  const { t } = useTranslation();
  const [submitted, setSubmitted] = React.useState(false);
  return (
    <div className="grid w-full max-w-lg gap-4">
      <Questionnaire
        items={QUESTIONS}
        shortcuts="letters"
        onSubmit={(e) => {
          e.preventDefault();
          setSubmitted(true);
        }}
        onReset={() => setSubmitted(false)}
      >
        <QuestionnaireProgress aria-label={t('preview.gallery.ai.qProgress')} />
        <QuestionnaireItem name="topic" required>
          <QuestionnaireTitle>{t('preview.gallery.ai.q1Title')}</QuestionnaireTitle>
          <QuestionnaireDescription>
            {t('preview.gallery.ai.q1Description')}
          </QuestionnaireDescription>
          <QuestionnaireChoices>
            <QuestionnaireChoice value="one">
              <span className="font-medium">{t('preview.gallery.ai.q1One')}</span>
              <QuestionnaireChoiceDescription>
                {t('preview.gallery.ai.q1OneHelp')}
              </QuestionnaireChoiceDescription>
            </QuestionnaireChoice>
            <QuestionnaireChoice value="two">
              <span className="font-medium">{t('preview.gallery.ai.q1Two')}</span>
              <QuestionnaireChoiceDescription>
                {t('preview.gallery.ai.q1TwoHelp')}
              </QuestionnaireChoiceDescription>
            </QuestionnaireChoice>
          </QuestionnaireChoices>
          <QuestionnaireError>{t('preview.gallery.ai.qRequired')}</QuestionnaireError>
        </QuestionnaireItem>
        <QuestionnaireItem name="timing">
          <QuestionnaireTitle>{t('preview.gallery.ai.q2Title')}</QuestionnaireTitle>
          <QuestionnaireChoices>
            <QuestionnaireChoice value="soon">{t('preview.gallery.ai.q2Soon')}</QuestionnaireChoice>
            <QuestionnaireChoice value="later">
              {t('preview.gallery.ai.q2Later')}
            </QuestionnaireChoice>
          </QuestionnaireChoices>
          <QuestionnaireError>{t('preview.gallery.ai.qOptional')}</QuestionnaireError>
        </QuestionnaireItem>
        <div className="flex flex-wrap gap-2">
          <QuestionnairePrevious>{t('preview.gallery.ai.qPrevious')}</QuestionnairePrevious>
          <QuestionnaireSkip>{t('preview.gallery.ai.qSkip')}</QuestionnaireSkip>
          <QuestionnaireNext>{t('preview.gallery.ai.qNext')}</QuestionnaireNext>
          <QuestionnaireSubmit>{t('preview.gallery.ai.qSubmit')}</QuestionnaireSubmit>
        </div>
      </Questionnaire>
      {submitted ? (
        <p role="status" className="text-sm text-muted-foreground">
          {t('preview.gallery.ai.qDone')}
        </p>
      ) : null}
    </div>
  );
}

function MessageScrollerExample() {
  const { t } = useTranslation();
  const messages = React.useMemo(
    () =>
      Array.from({ length: 14 }, (_, i) => ({
        id: `m${i}`,
        mine: i % 2 === 0,
        text: t('preview.gallery.ai.scrollerMessage', { n: i + 1 }),
      })),
    [t],
  );
  return (
    <MessageScrollerProvider>
      <MessageScroller className="h-64 w-full max-w-md rounded-lg border">
        <MessageScrollerViewport>
          <MessageScrollerContent className="p-3">
            {messages.map((m) => (
              <MessageScrollerItem key={m.id} messageId={m.id}>
                <Bubble align={m.mine ? 'end' : 'start'} variant={m.mine ? 'default' : 'secondary'}>
                  <BubbleContent>{m.text}</BubbleContent>
                </Bubble>
              </MessageScrollerItem>
            ))}
          </MessageScrollerContent>
        </MessageScrollerViewport>
        <MessageScrollerButton direction="end" label={t('preview.gallery.ai.scrollEnd')} />
      </MessageScroller>
    </MessageScrollerProvider>
  );
}

export function AiSection({ deferred = false }: { deferred?: boolean }) {
  const { t } = useTranslation();
  const [files, setFiles] = React.useState(['a', 'b']);
  return (
    <Section id="ai" frame={false} deferred={deferred}>
      <Example slug="bubble" name="Bubble">
        <div className="flex w-full max-w-md flex-col gap-4">
          {BUBBLE_VARIANTS.map((variant) => (
            <Bubble
              key={variant}
              variant={variant}
              align={variant === 'tinted' || variant === 'default' ? 'end' : 'start'}
            >
              <BubbleContent>{t(`preview.gallery.ai.bubble.${variant}`)}</BubbleContent>
            </Bubble>
          ))}
          <BubbleGroup>
            <Bubble variant="secondary">
              <BubbleContent>{t('preview.gallery.ai.bubbleGroupOne')}</BubbleContent>
            </Bubble>
            <Bubble variant="secondary">
              <BubbleContent>{t('preview.gallery.ai.bubbleGroupTwo')}</BubbleContent>
            </Bubble>
          </BubbleGroup>
        </div>
      </Example>
      <Example slug="message" name="Message">
        <MessageGroup className="w-full max-w-md">
          <Message>
            <MessageAvatar>
              <Avatar>
                <AvatarFallback>AS</AvatarFallback>
              </Avatar>
            </MessageAvatar>
            <MessageContent>
              <MessageHeader>{t('preview.gallery.ai.messageAuthor')}</MessageHeader>
              <Bubble variant="secondary">
                <BubbleContent>{t('preview.gallery.ai.messageBody')}</BubbleContent>
              </Bubble>
              <MessageFooter>{t('preview.gallery.ai.messageTime')}</MessageFooter>
            </MessageContent>
          </Message>
        </MessageGroup>
      </Example>
      <Example slug="marker" name="Marker" className="gap-4">
        <Marker>
          <MarkerContent>{t('preview.gallery.ai.markerDefault')}</MarkerContent>
        </Marker>
        <Marker>
          <MarkerIcon>
            <FileTextIcon aria-hidden="true" />
          </MarkerIcon>
          <MarkerContent>{t('preview.gallery.ai.markerIcon')}</MarkerContent>
        </Marker>
        <Marker role="status">
          <MarkerIcon>
            <Spinner aria-label={t('preview.gallery.ai.markerBusy')} />
          </MarkerIcon>
          <MarkerContent className="shimmer">{t('preview.gallery.ai.markerBusy')}</MarkerContent>
        </Marker>
        <Marker variant="border">
          <MarkerIcon>
            <SearchIcon aria-hidden="true" />
          </MarkerIcon>
          <MarkerContent>{t('preview.gallery.ai.markerBorder')}</MarkerContent>
        </Marker>
        <Marker variant="separator">
          <MarkerContent>{t('preview.gallery.ai.markerSeparator')}</MarkerContent>
        </Marker>
      </Example>
      <Example slug="attachment" name="Attachment">
        <AttachmentGroup className="w-full max-w-md">
          {files.map((id) => (
            <Attachment key={id} className="w-full">
              <AttachmentMedia>
                <FileTextIcon aria-hidden="true" />
              </AttachmentMedia>
              <AttachmentContent>
                <AttachmentTitle>{`synthetic-${id}.txt`}</AttachmentTitle>
                <AttachmentDescription>
                  {t('preview.gallery.ai.attachmentMeta')}
                </AttachmentDescription>
              </AttachmentContent>
              <AttachmentActions>
                <AttachmentAction
                  aria-label={t('preview.gallery.ai.attachmentRemove', {
                    name: `synthetic-${id}.txt`,
                  })}
                  onClick={() => setFiles((f) => f.filter((x) => x !== id))}
                >
                  <XIcon aria-hidden="true" />
                </AttachmentAction>
              </AttachmentActions>
            </Attachment>
          ))}
        </AttachmentGroup>
        {files.length === 0 ? (
          <Button variant="outline" size="sm" onClick={() => setFiles(['a', 'b'])}>
            {t('preview.gallery.ai.attachmentReset')}
          </Button>
        ) : null}
      </Example>
      <Example slug="trace" name="Trace">
        <Trace className="max-w-md">
          <TraceLine>
            <TraceIcon>
              <SearchIcon aria-hidden="true" />
            </TraceIcon>
            <TraceTitle>{t('preview.gallery.ai.traceTitle')}</TraceTitle>
            <TraceDescription>{t('preview.gallery.ai.traceDescription')}</TraceDescription>
          </TraceLine>
          <TraceCollapsible>
            <TraceCollapsibleTrigger>
              <TraceLine>
                <TraceTitle>{t('preview.gallery.ai.traceReasoning')}</TraceTitle>
              </TraceLine>
            </TraceCollapsibleTrigger>
            <TraceCollapsibleContent className="ps-4 text-sm text-muted-foreground">
              {t('preview.gallery.ai.traceReasoningBody')}
            </TraceCollapsibleContent>
          </TraceCollapsible>
        </Trace>
      </Example>
      <Example slug="message-scroller" name="Message Scroller">
        <MessageScrollerExample />
      </Example>
      <Example slug="questionnaire" name="Questionnaire">
        <QuestionnaireExample />
      </Example>
    </Section>
  );
}
