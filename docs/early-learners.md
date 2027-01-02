# Child View: worksheets for children who cannot read yet

Child View turns a Kindergarten to grade 2 worksheet into one question on a page. A child answers by tapping or talking. A grown-up opens it and sees the answers afterwards.

## Use it

1. Save a worksheet in the desktop app. **Save Intake Only** is enough. No model is needed.
2. For a Kindergarten to grade 2 profile, the assignment offers **Open Child View**. For any other level, press **Child View** in the sidebar. It never starts by itself.
3. The page for the grown-up comes first. Compare the list with the paper, then press **I Checked These. Start** and hand over the computer. See [Check the questions first](#check-the-questions-first).
4. To leave, hold **Grown-up** for about two seconds. A tap or a key does nothing. This keeps a child from leaving by accident. It is not a lock.

## Check the questions first

The app sees only the words of a worksheet. It cannot see pictures, so it cannot know whether a question makes sense without them. You have the paper, so you decide.

- **Your child gets these** lists questions as your child will see and hear them, with the directions and the story beside them. Each one says **With a picture** or **No picture**, which is what your child will have on screen. One press on **I Checked These. Start** agrees to all of them.
- **You keep these** lists the rest. The reason stands once above each group. The press on Start does not include them. **Ask It** gives one to your child, and **Ask These 5 Too** gives the whole group. When nothing is ready, that is the main button.
- **Direction** is the line that stands above the questions on the page. Something like "Find each sum." is only shown to you. Read it too.
- **Change** lets you write the question and its choices, and say how your child answers. **Undo** takes back the change of that one question.
- **Keep For Me** takes a question away from your child.
- **Also on the page** lists lines that seem to change no question, such as a title, a teacher's name, "Show your work" or a last "Draw a picture to show 3 + 5.". Read them. If one does change a question, keep that question.

Only a page of nothing but plain sums, or rows of objects to count, with no other line, needs no check. Then the button just says **Start**.

The app does not check what you agree to or write. Your decisions are kept with the worksheet. When the question, its choices, its story, a direction or another line of the page changes, the decision no longer counts and you are asked again. If another window decided something in the meantime, that stays, and you see the new list before the child starts.

## Let a local model write more

If a model is set up on this computer, **Let My Local Model Write More** asks it to turn the kept questions into ones that your child can tap. Only a model on this computer is used, never a paid or online one. It can take a minute, and you can go on meanwhile.

The app compares each reply with the page. A question must quote its own words, keep every name, number, sign and "not" of them in the same order, and add nothing. What fails is not used. The model can also say that a question needs a picture, and then you keep it. If nothing in the reply can be used, the page says so and you can try again. You check everything that it writes. It can still be clumsy or wrong.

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
- one sum with one number missing, up to 99, also several in a row, in columns or written downwards, one or more beside each other
- short number stories, and two sentences about somebody as the story for the questions under them
- choose one or several words, or the word for a gap
- sort items into named groups
- yes or no, true or false, this or that, multiple choice
- two or three words or letters that the direction names, such as "Write hot or cold." or "Write T if the sentence is true. Write F if it is false."
- a short question to answer by talking, or a sentence about the child to finish, such as "My favorite color is ___."

A rule must account for every word, number and sign of a question. If anything is left over, you keep the question. So it is with drawing and tracing, tables, clock times, money, big numbers and other languages. You also keep a question when the direction above it may ask for something else, when its story is not on the page, or when its words point at a picture or another question. Two groups of objects on one line are kept too, since nobody knows whether to count them together. When a question goes on from the one before it, the child hears both.

This is a guess from the words. A question in the first list can still need the paper, so look at all of them.

The app knows the right number only when the wording leaves no doubt, such as a sum or "Ana has 2 cats. Leo has 3 cats. How many cats do they have in all?". For other number stories the child gets tens and ones to tap, and the app claims no answer.

The rules were checked by hand on the worksheets in `tests/early_sheets`. Real worksheets differ.

The worksheet must be text. A photo has to be turned into text first.

## Without a voice or a speech tool

Everything works by tapping. Without a voice, the grown-up reads the questions out. The grown-up page explains what is missing the first time, and keeps one short line about it after that.

## Where the answers are

`output/<job-id>/child-answers.json` holds the child's answers. Drafts are never written there, and the child's answers are never written into a draft. When an answer changes, all earlier ones stay in the file. Words that the child did not confirm are marked that way. If the question, its story, a direction or another line of the worksheet changes later, the earlier answers are listed after the new questions. What the grown-up decided about the questions is in the same file. Two open windows add to the same file and lose nothing. What a grown-up writes is kept beside the child's answer. **Make A Page To Print** writes `child-worksheet.html` beside it, and never replaces an earlier page that is different.

## What tests cannot tell

The tests use a stand-in voice, microphone and speech tool, and press the buttons in a window that is not shown. Only real use can answer these:

- A real child: whether the words are clear, whether the buttons are easy to find, whether a page holds attention, and whether counting together feels kind.
- A real voice: whether the questions sound natural and slow enough on each system.
- A real microphone: how well a speech tool understands a young child. These tools are mostly made for adult voices, so expect wrong words.
