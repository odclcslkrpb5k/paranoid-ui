# Input methods

Chinese and Japanese are typed with several keys for each character, and a program beside ours makes one of the other: IBus or Fcitx. The toolkit works with
both, in an `Entry`, in an `Editor` and in the search field of a list. **An application has nothing to do for it.**

## What the user sees

What is being made stands where it will go, with a line below it, and the part that is being chosen is lit. The list to choose from is the input method's own
window, beside the caret. Whoever turns to something else meanwhile, by a click or Tab, keeps what is there or loses it: that is the input method's to say,
and Pinyin and Mozc say different things. A text that is selected is replaced as soon as something is being made, as by a letter.

## Whom it asks

**IBus's portal on the session's bus** (`org.freedesktop.portal.IBus`), which Fcitx 5 answers as well.

| Way | Why, or why not |
| --- | --- |
| That portal | One way for both. UTF-8, and `paranoid-dbus` is there already. It is there on Wayland too |
| XIM, X11's own | A binary protocol from 1994 with text in a coding of its time, and nothing for Wayland |
| GTK's modules | C, loaded into the program |

## When

**Only if the user has set one up,** and only once something is written in that takes one. Each key goes to another program, so nothing does unasked: before that there is not even a
connection to the bus. A program that asks for a password and for nothing else never has one. What counts is
`GTK_IM_MODULE`, then `XMODIFIERS`, then the desktop's setting `Gtk/IMModule`. `ibus`, `fcitx` and `fcitx5` are known; whoever names another, or `none`, has none here.
It is read once, when the program starts. The input method itself may come later, end and come back.

- **A secret never goes there:** an entry made with `secret` types without it. Nor does what belongs to a number, a menu or a shortcut outside of a text.
- **It is not told what is in the text** around the caret, though some ask. Korean and Vietnamese ones that change what was typed before may miss that.
- **Nobody else is believed.** Any program on the bus can say that something was typed. Only what the owner of the name says about our own place counts, and
  only since it has heard where the user writes now.
- What it says is limited to 1,000 characters while it is being made. What cannot be seen does not come in, as with what is pasted.

## Keys in their order

Its answer to a key takes 1 to 20 ms, and the first one 85 (measured with Pinyin of both, 2026-12-28). The program goes on drawing. But **nothing that the user does later
overtakes a key:** other keys, clicks and the focus are held until it is answered. After 2 s it is given up: the key and those after it type what they always
do, and the input method is asked for again on its own thread. So one that hangs costs 2 s once, and not the keyboard.

## In a view of your own

`View::writes_at` says where text goes in, or `None` while none does. With that, `write` is called with `Written::Composing`, to be shown at the caret in place of what
was shown before, and `Written::Text`, which is typed. `composed` gives back what is shown. The `Editor` does all three, in `editor/compose.rs`.

## Tried with

IBus 1.5.29 with libpinyin and Mozc, and Fcitx 5.1.7 with Pinyin, on a virtual screen (2026-12-28). Not yet by somebody who writes Chinese or Japanese every day.

**Not there:** the text around the caret, underlines of several kinds and colours, and a list of candidates in the toolkit's own look.
