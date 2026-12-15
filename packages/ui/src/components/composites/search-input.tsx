import { SearchIcon, XIcon } from 'lucide-react';
import * as React from 'react';
import { cn } from '../../lib/utils';
import { Input } from '../ui/input';

export interface SearchInputProps extends Omit<
  React.ComponentProps<'input'>,
  'value' | 'onChange' | 'type' | 'aria-label'
> {
  /** Accessible name (translated by the caller). */
  label: string;
  clearLabel: string;
  value: string;
  onValueChange: (value: string) => void;
}

/** Search field: a labelled input with a clear button; Escape clears it. */
export function SearchInput({
  label,
  clearLabel,
  value,
  onValueChange,
  className,
  onKeyDown,
  ...props
}: SearchInputProps) {
  return (
    <div role="search" className={cn('relative', className)} data-slot="search-input">
      <SearchIcon
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"
      />
      <Input
        type="search"
        aria-label={label}
        value={value}
        onChange={(e) => onValueChange(e.currentTarget.value)}
        onKeyDown={(e) => {
          onKeyDown?.(e);
          if (e.key === 'Escape' && value !== '') {
            e.preventDefault();
            e.stopPropagation();
            onValueChange('');
          }
        }}
        className="px-8 [&::-webkit-search-cancel-button]:hidden"
        {...props}
      />
      {value !== '' ? (
        <button
          type="button"
          aria-label={clearLabel}
          onClick={() => onValueChange('')}
          className="absolute top-1/2 right-1.5 flex size-6 -translate-y-1/2 items-center justify-center rounded-md text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
        >
          <XIcon aria-hidden="true" className="size-4" />
        </button>
      ) : null}
    </div>
  );
}
