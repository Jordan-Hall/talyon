import { describe, expect, it } from 'vitest';
import { reviewBot, telegramChatId, telegramVersion } from './telegram';

describe('Telegram reviewed settings boundary', () => {
  it('retains full signed Int64 chat IDs and nonnegative durable versions', () => {
    expect(telegramChatId('-9223372036854775808', '$')).toBe('-9223372036854775808');
    expect(telegramChatId('9223372036854775807', '$')).toBe('9223372036854775807');
    expect(telegramVersion('0', '$')).toBe('0');
    expect(telegramVersion('9223372036854775807', '$')).toBe('9223372036854775807');
    for (const invalid of ['0', '-0', '01', '+1', '9223372036854775808', '-9223372036854775809', 9007199254740993]) expect(() => telegramChatId(invalid, '$')).toThrow();
    for (const invalid of ['-1', '01', '+0', '9223372036854775808', 1]) expect(() => telegramVersion(invalid, '$')).toThrow();
  });
  it('requires explicit valid token replacement and an empty catalogue when clearing', () => {
    expect(reviewBot([], { token_action: 'preserve' }, '0')).toEqual({ token_action: 'preserve' });
    expect(reviewBot([], { token_action: 'change', bot_token: '  123:token  ' }, '0')).toEqual({ token_action: 'change', bot_token: '123:token' });
    for (const token of ['', 'one two', 'a\u0000b', 'x'.repeat(513)]) expect(() => reviewBot([], { token_action: 'change', bot_token: token }, '0')).toThrow();
    expect(() => reviewBot([{ chat_id: '-1', title: '', invite_link: '' }], { token_action: 'clear' }, '0')).toThrow('removing');
    expect(reviewBot([], { token_action: 'clear' }, '0')).toEqual({ token_action: 'clear' });
  });
  it('enforces unique groups, Unicode title length and safe Telegram HTTPS links', () => {
    const group = { chat_id: '-1001234567890123456', title: '🪙'.repeat(200), invite_link: 'https://t.me/+example' };
    expect(reviewBot([group], { token_action: 'preserve' }, '1')).toEqual({ token_action: 'preserve' });
    expect(() => reviewBot([group, group], { token_action: 'preserve' }, '1')).toThrow('unique');
    expect(() => reviewBot([{ ...group, title: '🪙'.repeat(201) }], { token_action: 'preserve' }, '1')).toThrow('200');
    for (const invite_link of ['http://t.me/group', 'https://evil.example/group', 'https://user:pass@t.me/group', 'https://t.me/group#token']) expect(() => reviewBot([{ ...group, invite_link }], { token_action: 'preserve' }, '1')).toThrow();
  });
});
