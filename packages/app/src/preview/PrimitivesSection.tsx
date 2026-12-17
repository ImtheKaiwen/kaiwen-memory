import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Button,
  ButtonGroup,
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
  InputGroupText,
  Input,
  Kbd,
  Spinner,
  ToggleGroup,
  ToggleGroupItem,
} from '@kaiwen-technologies/ui';
import { CircleAlertIcon, InboxIcon, InfoIcon } from 'lucide-react';
import { Section } from './Section';

// key names are not translated
const CTRL = 'Ctrl';
const K = 'K';

/** Official shadcn base-vega primitives used directly (the composites wrap the same parts). */
export function PrimitivesSection() {
  const { t } = useTranslation();
  const inputId = 'primitives-name';
  const amountId = 'primitives-amount';
  return (
    <Section id="primitives" synthetic={false}>
      <div className="grid grid-cols-1 gap-6 md:grid-cols-2">
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor={inputId}>{t('preview.primitives.fieldName')}</FieldLabel>
            <Input id={inputId} aria-describedby={`${inputId}-help`} />
            <FieldDescription id={`${inputId}-help`}>
              {t('preview.primitives.fieldNameHelp')}
            </FieldDescription>
          </Field>
          <Field>
            <FieldLabel htmlFor={amountId}>{t('preview.primitives.inputGroupLabel')}</FieldLabel>
            <InputGroup>
              <InputGroupAddon>
                <InputGroupText>#</InputGroupText>
              </InputGroupAddon>
              <InputGroupInput id={amountId} inputMode="numeric" />
              <InputGroupAddon align="inline-end">
                <Kbd>{`${CTRL} ${K}`}</Kbd>
              </InputGroupAddon>
            </InputGroup>
            <FieldDescription>{t('preview.primitives.inputGroupHint')}</FieldDescription>
          </Field>
        </FieldGroup>
        <div className="grid content-start gap-4">
          <ButtonGroup aria-label={t('preview.primitives.buttonGroupLabel')}>
            <Button variant="outline">{t('preview.primitives.first')}</Button>
            <Button variant="outline">{t('preview.primitives.second')}</Button>
            <Button variant="outline">{t('preview.primitives.third')}</Button>
          </ButtonGroup>
          <ToggleGroup
            variant="outline"
            aria-label={t('preview.primitives.toggleGroupLabel')}
            defaultValue={['list']}
          >
            <ToggleGroupItem value="list">{t('preview.primitives.viewList')}</ToggleGroupItem>
            <ToggleGroupItem value="grid">{t('preview.primitives.viewGrid')}</ToggleGroupItem>
          </ToggleGroup>
          <p className="flex flex-wrap items-center gap-1 text-sm text-muted-foreground">
            {t('preview.primitives.kbdHint')} <Kbd>{CTRL}</Kbd>+<Kbd>{K}</Kbd>{' '}
            {t('preview.primitives.kbdOpen')}
          </p>
          <p className="flex items-center gap-2 text-sm text-muted-foreground">
            <Spinner aria-label={t('preview.primitives.spinnerLabel')} />
            {t('preview.primitives.spinnerText')}
          </p>
        </div>
      </div>
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        <Alert>
          <InfoIcon aria-hidden="true" />
          <AlertTitle>{t('preview.primitives.alertTitle')}</AlertTitle>
          <AlertDescription>{t('preview.primitives.alertBody')}</AlertDescription>
        </Alert>
        <Alert variant="destructive">
          <CircleAlertIcon aria-hidden="true" />
          <AlertTitle>{t('preview.primitives.alertDangerTitle')}</AlertTitle>
          <AlertDescription>{t('preview.primitives.alertDangerBody')}</AlertDescription>
        </Alert>
      </div>
      <Empty className="border border-dashed">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <InboxIcon aria-hidden="true" />
          </EmptyMedia>
          <EmptyTitle role="heading" aria-level={3}>
            {t('preview.primitives.emptyTitle')}
          </EmptyTitle>
          <EmptyDescription>{t('preview.primitives.emptyBody')}</EmptyDescription>
        </EmptyHeader>
      </Empty>
    </Section>
  );
}
