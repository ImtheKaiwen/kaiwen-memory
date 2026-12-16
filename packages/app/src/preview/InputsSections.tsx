import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbSeparator,
  Button,
  Calendar,
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  DirectionProvider,
  Field,
  FieldDescription,
  FieldLabel,
  InputOTP,
  InputOTPGroup,
  InputOTPSeparator,
  InputOTPSlot,
  Label,
  NativeSelect,
  NativeSelectOption,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Slider,
  Switch,
} from '@kaiwen-technologies/ui';
import { format } from 'date-fns';
import { enUS } from 'date-fns/locale/en-US';
import { tr } from 'date-fns/locale/tr';
import { ChevronDownIcon } from 'lucide-react';
import * as React from 'react';
import { Example, Section } from './Section';

const FRUITS = ['apple', 'banana', 'cherry', 'date', 'elderberry'] as const;
const REFERENCE_DAY = new Date(2026, 11, 16);

function useDateLocale() {
  const { i18n } = useTranslation();
  return i18n.language.startsWith('tr') ? tr : enUS;
}

function DatePickerExample() {
  const { t } = useTranslation();
  const locale = useDateLocale();
  const [date, setDate] = React.useState<Date | undefined>();
  return (
    <Popover>
      <PopoverTrigger
        render={
          <Button
            variant="outline"
            data-empty={!date}
            aria-label={t('preview.gallery.inputs.datePickerLabel')}
            className="w-[212px] justify-between text-left font-normal data-[empty=true]:text-muted-foreground"
          />
        }
      >
        {date ? (
          format(date, 'PPP', { locale })
        ) : (
          <span>{t('preview.gallery.inputs.pickDate')}</span>
        )}
        <ChevronDownIcon data-icon="inline-end" aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent className="w-auto p-0" align="start">
        <Calendar
          mode="single"
          locale={locale}
          selected={date}
          onSelect={setDate}
          defaultMonth={date ?? REFERENCE_DAY}
        />
      </PopoverContent>
    </Popover>
  );
}

function DirectionExample() {
  const { t } = useTranslation();
  const [rtl, setRtl] = React.useState(false);
  const direction = rtl ? 'rtl' : 'ltr';
  return (
    <>
      <div className="flex items-center gap-2">
        <Switch id="gallery-rtl" checked={rtl} onCheckedChange={setRtl} />
        <Label htmlFor="gallery-rtl">{t('preview.gallery.inputs.rtl')}</Label>
      </div>
      <DirectionProvider direction={direction}>
        <div dir={direction} className="grid gap-4">
          <Slider aria-label={t('preview.gallery.inputs.slider')} defaultValue={[40]} />
          <Breadcrumb aria-label={t('preview.gallery.inputs.rtlBreadcrumb')}>
            <BreadcrumbList>
              <BreadcrumbItem>
                <BreadcrumbLink href="#inputs">
                  {t('preview.gallery.display.crumbHome')}
                </BreadcrumbLink>
              </BreadcrumbItem>
              <BreadcrumbSeparator />
              <BreadcrumbItem>
                <BreadcrumbLink href="#inputs">
                  {t('preview.gallery.display.crumbSection')}
                </BreadcrumbLink>
              </BreadcrumbItem>
            </BreadcrumbList>
          </Breadcrumb>
        </div>
      </DirectionProvider>
    </>
  );
}

export function InputsSection({ deferred = false }: { deferred?: boolean }) {
  const { t } = useTranslation();
  const locale = useDateLocale();
  // official object-item pattern: items carry a localized label, so the input shows the label, not the raw value
  const fruitItems = FRUITS.map((value) => ({
    value,
    label: t(`preview.gallery.inputs.fruits.${value}`),
  }));
  const [range, setRange] = React.useState<
    { from: Date | undefined; to?: Date | undefined } | undefined
  >();
  return (
    <Section id="inputs" frame={false} deferred={deferred}>
      <Example slug="combobox" name="Combobox">
        <Field className="max-w-xs">
          <FieldLabel htmlFor="gallery-combobox">{t('preview.gallery.inputs.combobox')}</FieldLabel>
          <Combobox items={fruitItems}>
            <ComboboxInput
              id="gallery-combobox"
              triggerLabel={t('preview.gallery.inputs.comboboxToggle')}
              placeholder={t('preview.gallery.inputs.comboboxPlaceholder')}
            />
            <ComboboxContent>
              <ComboboxEmpty>{t('preview.gallery.inputs.comboboxEmpty')}</ComboboxEmpty>
              <ComboboxList>
                {(item: { value: string; label: string }) => (
                  <ComboboxItem key={item.value} value={item}>
                    {item.label}
                  </ComboboxItem>
                )}
              </ComboboxList>
            </ComboboxContent>
          </Combobox>
          <FieldDescription>{t('preview.gallery.inputs.comboboxHelp')}</FieldDescription>
        </Field>
      </Example>
      <Example slug="native-select" name="Native Select">
        <Field className="max-w-xs">
          <FieldLabel htmlFor="gallery-native">{t('preview.gallery.inputs.native')}</FieldLabel>
          <NativeSelect id="gallery-native" defaultValue="fact">
            <NativeSelectOption value="fact">{t('preview.forms.kindFact')}</NativeSelectOption>
            <NativeSelectOption value="decision">
              {t('preview.forms.kindDecision')}
            </NativeSelectOption>
            <NativeSelectOption value="preference">
              {t('preview.forms.kindPreference')}
            </NativeSelectOption>
          </NativeSelect>
        </Field>
      </Example>
      <Example slug="slider" name="Slider">
        <div className="grid w-full max-w-xs gap-6">
          <Slider aria-label={t('preview.gallery.inputs.slider')} defaultValue={[35]} />
          <Slider aria-label={t('preview.gallery.inputs.sliderRange')} defaultValue={[20, 70]} />
        </div>
      </Example>
      <Example slug="input-otp" name="Input OTP">
        <InputOTP maxLength={6} aria-label={t('preview.gallery.inputs.otp')}>
          <InputOTPGroup>
            <InputOTPSlot index={0} />
            <InputOTPSlot index={1} />
            <InputOTPSlot index={2} />
          </InputOTPGroup>
          <InputOTPSeparator />
          <InputOTPGroup>
            <InputOTPSlot index={3} />
            <InputOTPSlot index={4} />
            <InputOTPSlot index={5} />
          </InputOTPGroup>
        </InputOTP>
        <p className="text-sm text-muted-foreground">{t('preview.gallery.inputs.otpNote')}</p>
      </Example>
      <Example slug="calendar" name="Calendar">
        <div className="flex flex-wrap gap-4">
          <Calendar
            mode="range"
            locale={locale}
            defaultMonth={REFERENCE_DAY}
            selected={range}
            onSelect={setRange}
            className="rounded-lg border"
          />
        </div>
      </Example>
      <Example slug="date-picker" name="Date Picker">
        <DatePickerExample />
        <p className="text-sm text-muted-foreground">
          {t('preview.gallery.inputs.datePickerNote')}
        </p>
      </Example>
      <Example slug="direction" name="Direction">
        <DirectionExample />
      </Example>
    </Section>
  );
}
