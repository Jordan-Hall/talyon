import { describe, expect, it, vi } from 'vitest';
import { moduleOnce } from './module-once';

describe('WASM module initialization ownership', () => {
  it('shares concurrent initialization and keeps initialized modules', async () => {
    const initialize = vi.fn(async (input?: string) => ({ input }));
    const load = moduleOnce(initialize);
    const first = load('module-a'); const second = load('module-b');
    expect(first).toBe(second);
    const value = await first;
    expect(await load()).toBe(value);
    expect(initialize).toHaveBeenCalledExactlyOnceWith('module-a');
  });
  it('allows a new attempt after failed initialization without poisoning the cache', async () => {
    const initialize = vi.fn<(input?: string) => Promise<string>>()
      .mockRejectedValueOnce(new Error('Initialization failed'))
      .mockResolvedValueOnce('actual module');
    const load = moduleOnce(initialize);
    await expect(load('failed bytes')).rejects.toThrow('failed');
    expect(await load('replacement bytes')).toBe('actual module');
    expect(await load()).toBe('actual module');
    expect(initialize).toHaveBeenCalledTimes(2);
  });
});
