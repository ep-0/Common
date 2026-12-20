# How to write lessons for Common

Lessons are one plain text file, saved as .md, for one book. Common shows them chapter by chapter and talks each idea over with the reader. The reader has the book beside them: lessons point into the book and do not replace it.

## The file

    ---
    common-lessons: 1
    id: hume-treatise
    work: A Treatise of Human Nature
    author: David Hume
    year: 1739
    edition: the edition your page or paragraph numbers belong to
    link: https://www.gutenberg.org/ebooks/4705
    lessons-by: your name, or the name of the AI
    ---

    # A title, if you want one
    A few lines about the book and how to read it.

    ## Title of the chapter {#short-id}
    Place: where it is in the book
    Read: what to read now, and what to look out for.

    ### Argument
    1. The steps of the chapter, one sentence each.

    ### Idea: A short title {#short-id}
    Text: What the author of the book holds and why, in your own words. Three to eight sentences.
    Passage: "A few words from the book" (paragraph 3)
    Question: One question the reader can think about.
    A good answer covers:
    - one point
    - another point
    Hint: An example or a smaller question that helps.
    Misreading: How this is often misunderstood, and what is wrong with that.
    Objection: The strongest thing to say against it.
    Reply: What the author of the book could say back.

    ### Terms
    - **word**: what it means in this chapter

    ### Connects with
    - #id-of-another-chapter: how they belong together

    ### Essay questions
    - A question worth some pages.

Needed are: common-lessons, work and author at the top, and in every chapter at least one idea with one question. All the rest can be left out. An idea can have several passages, questions, misreadings and objections.

## What makes good lessons

- Follow the book's own order. Two to six ideas in a chapter, one to three questions for each idea.
- Say whose view it is. "Hume holds that..." is better than "It is true that...".
- Ask questions that can't be answered with yes or no, or by copying a sentence.
- "A good answer covers" has two to four points. Each is one thing a reader could say in their own words, complete in itself. The reader doesn't see them at first. The AI sees them only when the reader asks what is missing.
- Give the objections a serious reader would raise, also those you can't answer.
- Quote little, and exactly. Quote a translation only if you may. If you are not sure of the words, describe the passage and leave the quotation out.
- Give page or paragraph numbers only if you know them, and name the edition.
- If scholars disagree about a passage, say so.
- Put the most important sentences of Text first. In a discussion the AI sees about the first 1,200 characters.
- Keep it short. At most 200 characters for a title, 2,500 for a text, 400 for a question or a passage, 240 for a point, 300 for a hint, 600 for a misreading, an objection or a reply.

## If you change the file later

Keep the ids in {#...} as they are: small letters, digits and hyphens. The reader's notes hold on to them. You can change titles and texts freely, and add, move or remove chapters.

## Plain text only

Emphasis, lists and quotations are fine. Pictures, tables and HTML are not shown.

## If you are an AI

Ask which book, which edition and which chapters are wanted if you were not told. Write only what you know about this book. Never invent a quotation, a page number or a chapter: leave it out, and tell the person what you left out. Answer with the file only, from the first line "---" on.
