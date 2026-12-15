import { describe, expect, it } from 'vitest';
import { cn } from '../src';

describe('cn', () => {
  it('merges conflicting tailwind classes, last wins', () => {
    expect(cn('p-2', 'p-4')).toBe('p-4');
    expect(cn('a', 'b'.length > 5 && 'b', undefined, 'c')).toBe('a c');
  });
});
