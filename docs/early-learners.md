# Child View: worksheets for children who cannot read yet

Child View turns a Kindergarten to grade 2 worksheet into one question on a page. A child answers by tapping or talking. A grown-up opens it and sees the answers afterwards.

## Use it

1. Save a worksheet in the desktop app. **Save Intake Only** is enough. No model is needed.
2. For a Kindergarten to grade 2 profile, the assignment offers **Open Child View**. For any other level, press **Child View** in the sidebar. It never starts by itself.
3. Read the grown-up page: it lists every question, and which ones the app could not read. Press **Start** and hand over the computer.
4. To leave, hold **Grown-up** for about two seconds. A tap or a key does nothing. This keeps a child from leaving by accident. It is not a lock.

## What the child sees

- One question, read aloud with the voice of the computer, and **Hear It Again**.
- A picture when the question gives the data, such as seven apples.
- Number buttons, or a button for each choice. Every button is at least 64 px high and wide, and its words are spoken when it is tapped.
- **Talk** for a spoken answer. The app shows and says what it heard. If it is not sure, it asks again and never picks for the child.
- **Back**, **Skip** and **Next**.

There are no scores, timers or marks. When the app worked out a number itself and the child chose another one, it offers once to count together. The child can always go on.

## What the app can read

Fixed rules find these questions in English worksheets:

- count and write a number, add more, take away, and sums up to 99
- choose one or several words
- sort items into named groups
- yes or no, true or false, this or that, multiple choice
- say a short answer

Everything else goes to the grown-up with the reason: drawing and tracing, pictures that are only on the paper, tables, numbers that are too big, other languages, and anything the rules do not understand. The app does not guess. It only knows the right number when it worked it out from the worksheet, such as by counting listed objects.

The worksheet must be text. A photo has to be turned into text first.

## Without a voice or a speech tool

Everything works by tapping. Without a voice, the grown-up reads the questions out. The grown-up page explains what is missing the first time, and keeps one short line about it after that.

## Where the answers are

`output/<job-id>/child-answers.json` holds the child's answers. Drafts are never written there, and the child's answers are never written into a draft. When an answer changes, the earlier ones stay in the file. What a grown-up writes is kept beside the child's answer. **Make A Page To Print** writes `child-worksheet.html` beside it, and never replaces an earlier page that is different.

## What tests cannot tell

The tests use a stand-in voice, microphone and speech tool, and press the buttons in a window that is not shown. Only real use can answer these:

- A real child: whether the words are clear, whether the buttons are easy to find, whether a page holds attention, and whether counting together feels kind.
- A real voice: whether the questions sound natural and slow enough on each system.
- A real microphone: how well a speech tool understands a young child. These tools are mostly made for adult voices, so expect wrong words.
