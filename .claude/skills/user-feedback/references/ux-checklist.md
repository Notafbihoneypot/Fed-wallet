# UX checklist for VoidKey

Use it to check a reported problem and any proposed fix.

## Clarity
- Every action gives visible feedback within a second: progress, a result, or a reason it can't happen. No silent returns.
- Errors say what happened and the next step in plain words, never a raw code alone.
- The same thing has the same name everywhere (glossary: `docs/CONTEXT.md`).
- Headings say what a prompt is for ("Authorize payment", not a generic "Authenticate").

## Safety and privacy
- Authentication and confirmation only before steps that move money or reveal secrets.
- Secrets are never selectable text; copies go through the clearable sensitive clipboard.
- Nothing private on the lock screen, in notifications, on a watch or in logs unless the owner decided it.
- Destructive actions name what will be lost and need a separate confirmation.

## Layout and visuals
- Dialogs and sheets use the app's own colours (all theme colour roles set in `RetroTheme.kt`).
- Opening a prompt never rebuilds or moves the screen behind it.
- Works at large font sizes and display sizes without clipping important text or buttons.
- Touch targets at least 48 dp; nothing important only distinguishable by colour.

## Accessibility
- Every icon-only button has a content description for TalkBack.
- Text contrast meets WCAG AA on the dark theme.
- Status changes that matter (sync done, payment received) are announced, not only shown.

## Flow
- The user can always tell which network (Mainnet or Stagenet), wallet and route (Direct or Tor) they are using before sending.
- Long waits show real progress and a way to stop.
- After a failure, the screen returns to a state the user can act on.
