# Security policy

## Reporting

Please [report security problems privately](https://github.com/RealWhyKnot/MultiWindowShare/security/advisories/new). I try to reply within 7 days and give you a first assessment within 14. There's no bug bounty.

If it's a capture problem, the part I usually can't see from my end is what the other person on the call got. Did you both hear the sound, or could only one of you hear it? What was open at the time, which windows did you pick and how did you start MultiWindowShare? A list of steps I can try on my own machine helps a lot more than a recording of a private call. Please include your Windows and MultiWindowShare versions, too.

## In scope

Suppose you share two windows and the person on the other end can see a third one. Or you turn off **Share app sound** and they can still hear the game. Those are both things I'd like to hear about, even if you can only get it to happen with one particular app.

I'd also like to know if another program can get at the mix as it passes between the two processes, if you can run code through a window title or release note, or if you can get the updater to run something that doesn't match the checksum. That goes for setup writing to files outside its own folders, too.

## Out of scope

If you share one browser window and somebody hears a video playing in another tab, that's expected. Windows includes the browser's child processes in the audio. If you're just getting a black picture or the sound breaks up, please [open an issue](https://github.com/RealWhyKnot/MultiWindowShare/issues/new).

## Disclosure

Please give me a chance to fix it before you post the details. We can work out a date together. Let me know if you'd rather leave your name off the advisory.
