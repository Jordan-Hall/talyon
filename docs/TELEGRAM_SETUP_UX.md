# Telegram setup for everyday users

## Layout alternatives considered

| Guided steps (selected) | All-in-one form | Separate settings + connection page |
| --- | --- | --- |
| Connection summary → one current step → next action | Summary → application ID + hash + storage password + phone + code fields | Connection page → settings page for technical setup → return to sign in |
| Shows only the input Telegram currently needs; useful on small screens | Quick for developers, but exposes too much terminology and makes the sequence unclear | Clean connection page, but users can lose their place and cannot tell what is missing |

Selected: a compact connection card, guided connection setup, then phone/code/password prompts driven by the engine state. Keep diagnostics collapsed and provide a direct link to channel settings after sign-in. Use explicit buttons for sign-in; viewing status never starts or retries login.

## Boundaries

- Application ID/hash and the same local storage password remain required by the current engine. Explain these instead of pretending that a phone number alone is enough.
- An ordinary-user release still needs TDLib bundled and an application-owned Telegram API registration/provisioning design. This UI change does not complete those release tasks.
- Opening the panel only reads the engine’s cached status. While visible, it may observe cached status updates; those reads do not invoke Telegram authentication.
- Failed status reads stop automatic observation. Failed/uncertain writes are not repeated.
- Disconnect stops the reader; it does not revoke the saved Telegram session or change channel trading modes.
- Login inputs stay in memory and are cleared after submission or leaving the screen. They are not saved in UI restoration state.

## Reference

Telegram describes state-driven authorization and the required application credentials in its [TDLib getting-started guide](https://core.telegram.org/tdlib/getting-started).

## Implemented behavior

- Human-readable states distinguish stopped, signing in, signed in but waiting for a network connection, connected, and closing.
- Each authorization step has its own explanation, keyboard and action label. Phone/email remain readable; codes and passwords are masked.
- Telegram's wait deadline disables sign-in and expires on screen without starting a new request.
- A running reader's cached status is observed while the screen is resumed. Observation stops on a failed read; a manual check can resume it. No observer calls the login action endpoint.
- Rust marks a login request pending before it reaches the worker queue and rejects duplicate, wrong-step and cooldown submissions before queueing. Disconnect remains available during a pending request or cooldown.
- Successful sign-in links directly to the existing Channels tab. Channel modes are never changed by the setup flow.
- Installation and authentication errors have plain-language guidance; raw status and diagnostic counters are collapsed under help. Closing the reader preserves the last server error for diagnosis.

The new controller tests use only in-memory storage, a simulated transport and an unconsumed action queue. They do not load TDLib, start a Telegram client, send codes, or contact a broker.
