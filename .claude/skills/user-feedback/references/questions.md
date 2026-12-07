# Questions worth asking

Ask at most three, all at once, in plain words. Pick the ones that change the diagnosis.

## Almost always useful
- Which VoidKey version? (Settings, bottom of the page: "VoidKey · …")
- Which phone and Android version? (Phone Settings → About phone)
- What exactly happened, step by step, and what did they expect instead?

## Install problems
- Did they install the signed file or the one named UNSIGNED?
- Do they already have VoidKey installed, and which version?
- The exact message on screen (a screenshot of the installer is fine).

## Crashes and freezes
- At which step: opening, unlocking, settings, syncing, reviewing a payment, after authenticating?
- Does it happen every time, or only sometimes?
- Did the previous version work on the same phone?
- For crashes only, and only if the owner is comfortable with it: the crash log (`adb logcat -b crash -d`), checked for addresses before sharing.

## Notifications and watches
- Does the alert appear on the phone, on the watch, or nowhere?
- Which watch, and which companion app (Galaxy Wearable for Samsung, Gadgetbridge for PineTime)?
- Was the phone in use or locked when the payment arrived, and was background sync on?

## Network and sync
- Direct or Tor? (Never the node address.)
- Is the wallet "up to date" in the notification, or stuck at a percentage?

## Looks wrong
- A screenshot of an Android screen or notification, or a description of what looks wrong and where.
- Dark mode, large font or display size changes on the phone?
