# Child View: worksheets for children who cannot read yet

Child View turns a Kindergarten to grade 2 worksheet into one question on a page. A child answers by tapping or talking. A grown-up opens it and sees the answers afterwards.

## Use it

1. Save a worksheet in the desktop app. **Save Intake Only** is enough. No model is needed.
2. For a Kindergarten to grade 2 profile, the assignment offers **Open Child View**. For any other level, press **Child View** in the sidebar. It never starts by itself.
3. Look through the grown-up page. It lists every question the way your child will see it. See [Check the questions first](#check-the-questions-first). Press **Start** and hand over the computer.
4. To leave, hold **Grown-up** for about two seconds. A tap or a key does nothing. This keeps a child from leaving by accident. It is not a lock.

## Check the questions first

Your child gets only the questions marked **Ready**. When all of them are ready, just press **Start**. For the others, one or two taps are often enough:

- A line that the app does not understand stands at the top. Press **It Changes No Question** for a title, or **It Is The Story** for a text that the questions are about. The questions near it are then read again.
- **Ask It Like This** agrees to a question as shown.
- **Change It** or **Make It A Question** lets you write the question and its choices, and say how your child answers.
- **Keep It For Me** takes a question away from your child.

The app does not check what you agree to or write, so compare it with the paper. Your changes are kept with the worksheet. **Undo My Changes** takes all of them back.

## What the child sees

- One question, read aloud with the voice of the computer, and **Hear It Again**.
- A picture when the question gives the data, such as seven apples.
- Number buttons, or a button for each choice. Every button is at least 64 px high and wide, and its words are spoken when it is tapped.
- **Talk** for a spoken answer. The app shows and says what it heard. If it is not sure, it asks again and never picks for the child.
- **Back**, **Skip** and **Next**. Each of these, and **Talk** and **Hear It Again**, also has a drawn sign. Skip and leaving keep what the child chose or said already.

There are no scores, timers or marks. When the app worked out a number itself and the child chose another one, it offers once to count together. The child can always go on.

## What the app can read

Fixed rules know whole sentences, and only these kinds of questions in English worksheets:

- count a row of the same thing and write how many
- one sum with one number missing, up to 99, also several in a row or in two columns
- short number stories
- choose one or several words, or the word for a gap
- sort items into named groups
- yes or no, true or false, this or that, multiple choice
- a short question to answer by talking

A rule must account for every word, number and sign of a question. If anything is left over, the question waits for the grown-up with the reason. So do drawing and tracing, pictures and graphs on the paper, tables, clock times, money, two instructions in one question, a question that goes on from the one before it, a question about a story that the app cannot find, big numbers and other languages.

The lines around a question count too. The app knows a short list of directions, such as "Add." or "Circle all that apply.", and plain titles made of subjects and topics. Any other line makes the questions near it wait: the ones in its part and in the part before it, or the whole page when it stands at the top or at the end.

So expect most questions of a typical worksheet to wait at first. On the ordinary worksheets that we checked, about one question in four was ready at once, and another one in four needed one tap. Every line of the page is in a question, in a story, in the notes or in the list of lines to look at.

The app knows the right number only when the wording leaves no doubt, such as a sum or "Ana has 2 cats. Leo has 3 cats. How many cats do they have in all?". For other number stories the child gets tens and ones to tap, and the app claims no answer.

The rules were checked by hand on the worksheets in `tests/early_sheets`. Real worksheets differ, so look at the list before you hand over the computer.

The worksheet must be text. A photo has to be turned into text first.

## Without a voice or a speech tool

Everything works by tapping. Without a voice, the grown-up reads the questions out. The grown-up page explains what is missing the first time, and keeps one short line about it after that.

## Where the answers are

`output/<job-id>/child-answers.json` holds the child's answers. Drafts are never written there, and the child's answers are never written into a draft. When an answer changes, all earlier ones stay in the file. Words that the child did not confirm are marked that way. If the worksheet or the wording of a question changes later, answers to the old questions are listed after the new ones. What the grown-up decided about the questions is in the same file. Two open windows add to the same file and lose nothing. What a grown-up writes is kept beside the child's answer. **Make A Page To Print** writes `child-worksheet.html` beside it, and never replaces an earlier page that is different.

## What tests cannot tell

The tests use a stand-in voice, microphone and speech tool, and press the buttons in a window that is not shown. Only real use can answer these:

- A real child: whether the words are clear, whether the buttons are easy to find, whether a page holds attention, and whether counting together feels kind.
- A real voice: whether the questions sound natural and slow enough on each system.
- A real microphone: how well a speech tool understands a young child. These tools are mostly made for adult voices, so expect wrong words.
