import { DecodeError, type Decoder } from './decode';
import { Problem } from './http';

const MAX_I64 = 9223372036854775807n;
const MIN_I64 = -9223372036854775808n;
export const telegramVersion: Decoder<string> = (value, path) => {
  if (typeof value !== 'string' || !/^(0|[1-9]\d*)$/.test(value) || BigInt(value) > MAX_I64) throw new DecodeError(path, 'canonical nonnegative Int64 string');
  return value;
};
export const telegramChatId: Decoder<string> = (value, path) => {
  if (typeof value !== 'string' || !/^-?[1-9]\d*$/.test(value) || BigInt(value) < MIN_I64 || BigInt(value) > MAX_I64) throw new DecodeError(path, 'canonical nonzero signed Int64 string');
  return value;
};
export type BotTokenAction = { token_action: 'preserve' } | { token_action: 'clear' } | { token_action: 'change'; bot_token: string };
export function reviewBot(groups: readonly { chat_id: string; title: string; invite_link: string }[], action: BotTokenAction, version: string): BotTokenAction {
  telegramVersion(version, '$.expected_version');
  if (groups.length > 100 || new Set(groups.map(group => group.chat_id)).size !== groups.length) throw new Problem('Choose up to 100 unique Telegram groups.');
  const bytes = new TextEncoder();
  for (const group of groups) {
    telegramChatId(group.chat_id, '$.groups.chat_id');
    if (Array.from(group.title).length > 200) throw new Problem('Group titles must be at most 200 characters.');
    if (bytes.encode(group.invite_link).length > 2048) throw new Problem('Group invite links must be at most 2048 bytes.');
    if (group.invite_link) {
      let url: URL;
      try { url = new URL(group.invite_link); } catch { throw new Problem('Choose an HTTPS Telegram invite link.'); }
      if (url.protocol !== 'https:' || !['t.me', 'telegram.me'].includes(url.hostname) || url.username || url.password || url.hash) throw new Problem('Choose an HTTPS invite link on t.me or telegram.me without credentials or a fragment.');
    }
  }
  if (action.token_action === 'clear' && groups.length) throw new Problem('Clearing the bot also requires removing its groups.');
  if (action.token_action === 'change') {
    const token = action.bot_token.trim();
    if (!token || bytes.encode(token).length > 512 || /[\s\p{Cc}]/u.test(token)) throw new Problem('Enter a bot token up to 512 bytes without spaces or control characters.');
    return { token_action: 'change', bot_token: token };
  }
  return action;
}
