import { useLocale } from '../state/appearance';
import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  Badge,
  Button,
  Checkbox,
  FilterBar,
  FormField,
  Input,
  Label,
  RadioGroup,
  RadioGroupItem,
  SearchInput,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
  Textarea,
  toast,
} from '@kaiwen-technologies/ui';
import * as React from 'react';
import { Section } from './Section';

export function ButtonsSection() {
  const { t } = useTranslation();
  return (
    <Section id="buttons" synthetic={false}>
      <div className="flex flex-wrap gap-2">
        <Button>{t('preview.buttons.primary')}</Button>
        <Button variant="secondary">{t('preview.buttons.secondary')}</Button>
        <Button variant="outline">{t('preview.buttons.outline')}</Button>
        <Button variant="ghost">{t('preview.buttons.ghost')}</Button>
        <Button variant="destructive">{t('preview.buttons.destructive')}</Button>
        <Button disabled>{t('preview.buttons.disabled')}</Button>
      </div>
      <div className="flex flex-wrap gap-2">
        <Badge>{t('preview.buttons.badgeDefault')}</Badge>
        <Badge variant="secondary">{t('preview.buttons.badgeSecondary')}</Badge>
        <Badge variant="outline">{t('preview.buttons.badgeOutline')}</Badge>
      </div>
    </Section>
  );
}

export function FormsSection() {
  const { t } = useTranslation();
  const [search, setSearch] = React.useState('');
  const [kindFilter, setKindFilter] = React.useState<string | null>(null);
  const kinds = kindItems(t);
  const activeCount = (search ? 1 : 0) + (kindFilter ? 1 : 0);
  return (
    <Section id="forms" synthetic={false}>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <FormField label={t('preview.forms.text')} description={t('preview.forms.textHelp')}>
          {(c) => <Input {...c} />}
        </FormField>
        <FormField label={t('preview.forms.textarea')}>{(c) => <Textarea {...c} />}</FormField>
        <div className="flex items-center gap-2">
          <Checkbox id="pv-check" />
          <Label htmlFor="pv-check">{t('preview.forms.checkbox')}</Label>
        </div>
        <div className="flex items-center gap-2">
          <Switch id="pv-switch" />
          <Label htmlFor="pv-switch">{t('preview.forms.switch')}</Label>
        </div>
        <fieldset className="grid min-w-0 gap-2">
          <legend className="mb-1 text-sm font-medium">{t('preview.forms.radio')}</legend>
          <RadioGroup defaultValue="a" aria-label={t('preview.forms.radio')}>
            <div className="flex items-center gap-2">
              <RadioGroupItem value="a" id="pv-ra" />
              <Label htmlFor="pv-ra">{t('preview.forms.radioA')}</Label>
            </div>
            <div className="flex items-center gap-2">
              <RadioGroupItem value="b" id="pv-rb" />
              <Label htmlFor="pv-rb">{t('preview.forms.radioB')}</Label>
            </div>
          </RadioGroup>
        </fieldset>
        <FormField label={t('preview.forms.select')}>
          {(c) => (
            <Select items={kinds} defaultValue="fact">
              <SelectTrigger id={c.id} className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent alignItemWithTrigger={false}>
                {kinds.map((k) => (
                  <SelectItem key={k.value} value={k.value}>
                    {k.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </FormField>
      </div>
      <div className="grid gap-3">
        <SearchInput
          label={t('preview.forms.search')}
          clearLabel={t('common.clear')}
          value={search}
          onValueChange={setSearch}
          className="max-w-md"
        />
        <FilterBar
          label={t('preview.forms.filters')}
          resetLabel={t('common.reset')}
          activeCount={activeCount}
          activeSummary={t('preview.forms.filterActive', { count: activeCount })}
          onReset={() => {
            setSearch('');
            setKindFilter(null);
          }}
        >
          <Select items={kinds} value={kindFilter} onValueChange={setKindFilter}>
            <SelectTrigger aria-label={t('preview.forms.filterKind')}>
              <SelectValue placeholder={t('preview.forms.filterKind')} />
            </SelectTrigger>
            <SelectContent alignItemWithTrigger={false}>
              {kinds.map((k) => (
                <SelectItem key={k.value} value={k.value}>
                  {k.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </FilterBar>
      </div>
    </Section>
  );
}

function kindItems(t: ReturnType<typeof useTranslation>['t']) {
  return [
    { value: 'fact', label: t('preview.forms.kindFact') },
    { value: 'decision', label: t('preview.forms.kindDecision') },
    { value: 'preference', label: t('preview.forms.kindPreference') },
  ];
}

export function ValidationSection() {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const [title, setTitle] = React.useState('');
  const [kind, setKind] = React.useState<string | null>(null);
  const [errors, setErrors] = React.useState<{ title?: string; kind?: string }>({});
  const titleRef = React.useRef<HTMLInputElement>(null);
  const kinds = kindItems(t);

  function submit(e: React.FormEvent) {
    e.preventDefault();
    const next: { title?: string; kind?: string } = {};
    if (title.trim() === '') next.title = t('preview.validation.errorRequired');
    else if (title.trim().length < 3) next.title = t('preview.validation.errorTooShort');
    if (!kind) next.kind = t('preview.validation.errorKind');
    setErrors(next);
    if (next.title) {
      titleRef.current?.focus();
      return;
    }
    if (next.kind) return;
    toast.add({
      title: t('preview.validation.saved'),
      description: t('preview.validation.savedBody'),
      type: 'success',
    });
    setTitle('');
    setKind(null);
  }

  return (
    <Section id="validation">
      <form
        noValidate
        lang={locale}
        onSubmit={submit}
        className="grid max-w-md gap-4"
        aria-label={t('preview.sections.validation')}
      >
        <FormField
          label={t('preview.validation.title')}
          description={t('preview.validation.titleHelp')}
          error={errors.title}
          required
          requiredLabel={t('common.required')}
        >
          {(c) => (
            <Input
              {...c}
              ref={titleRef}
              value={title}
              onChange={(e) => setTitle(e.currentTarget.value)}
            />
          )}
        </FormField>
        <FormField label={t('preview.validation.body')}>{(c) => <Textarea {...c} />}</FormField>
        <FormField
          label={t('preview.validation.kind')}
          error={errors.kind}
          required
          requiredLabel={t('common.required')}
        >
          {(c) => (
            <Select items={kinds} value={kind} onValueChange={setKind}>
              <SelectTrigger
                id={c.id}
                className="w-full"
                {...(c['aria-invalid'] ? { 'aria-invalid': true } : {})}
                {...(c['aria-describedby'] ? { 'aria-describedby': c['aria-describedby'] } : {})}
              >
                <SelectValue placeholder={t('preview.forms.selectPlaceholder')} />
              </SelectTrigger>
              <SelectContent alignItemWithTrigger={false}>
                {kinds.map((k) => (
                  <SelectItem key={k.value} value={k.value}>
                    {k.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </FormField>
        <Button type="submit" className="w-fit">
          {t('preview.validation.submit')}
        </Button>
      </form>
    </Section>
  );
}
