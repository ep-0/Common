---
common-lessons: 1
id: godel-escher-bach
work: "Gödel, Escher, Bach: an Eternal Golden Braid"
author: Douglas Hofstadter
year: 1979
edition: Places are given by chapter and dialogue, because page numbers differ between printings.
link: https://en.wikipedia.org/wiki/G%C3%B6del,_Escher,_Bach
lessons-by: Common, written with an AI
---

# Hofstadter, Gödel, Escher, Bach

The book asks how a self, with meanings and consciousness, can come out of matter that has neither. Its answer goes by way of a theorem of logic. Kurt Gödel showed in 1931 that a formal system strong enough for arithmetic contains a sentence which, read in a certain way, speaks of itself. Hofstadter thinks that something of this kind, which he calls a strange loop, lies at the bottom of what we call "I".

Before each chapter stands a dialogue, mostly between Achilles and the Tortoise. Read the dialogue first, then the chapter, then the lesson. The dialogue acts out what the chapter goes on to explain, often in its own form as well. Keep paper at hand: a formal system is understood by using it.

On a first reading you can pass lightly over the transition networks in Chapter V, the long derivations in VII and VIII, the texts of programs in XIII, the rules of Typogenetics in XVI and the grammars in XVIII. Chapters IX and XIV carry the rest and should not be skipped. If time is short, the Introduction and Chapters I, II, IV, VI, IX, XI, XIV, XV and XX hold the philosophical argument together. Newer printings begin with a preface written in 1999, which is better read at the end.

The book is in copyright. These lessons quote nothing from it, and say where to look instead. Objections given under a name were really made by that person, some of them against views of this kind and not against this book, and some of them after 1979. Objections without a name are ones a reader may raise. Where a reply says what Hofstadter could say, it is an attempt to answer for him; otherwise it is told after the book, or after the later work that is named.

## Introduction: A Musico-Logical Offering {#intro}

Place: Introduction (the Three-Part Invention, which follows it, is taken with Chapter I)

Read: The whole Introduction. Look for three loops: a canon by Bach that climbs through the keys and returns, Escher's stairs and hands, and Gödel's sentence. Ask each time what the levels are. The pages on logic are a summary of what the book builds up slowly later, and need not be mastered now.

### Argument

1. In some orders of levels one goes only up, or only down, and still arrives where one started.
2. The liar paradox is such a strange loop in language.
3. Russell and Whitehead tried to keep loops out of logic by sorting it into types.
4. Gödel found one within arithmetic.
5. So no consistent system of rules of that strength proves every truth of arithmetic.
6. Computers bring up a related question: can rigid rules give rise to flexible behaviour?
7. Perhaps they can, if there are rules on many levels and some of them bear on themselves.

### Idea: Strange loops {#loop}

Text: A strange loop, in Hofstadter's sense, is a path through an order of levels that keeps to one direction, up or down, and still comes out where it began. His first examples are a canon from Bach's Musical Offering that rises a whole tone with each repetition until it has regained its first key an octave higher, Escher's pictures of endless stairs and of two hands drawing each other, and Gödel's sentence of arithmetic, which speaks of its own provability. Two things have to come together: an order of levels, so that "up" means something, and a return which that order seems to exclude. By this measure a mere circle, like the hours of the day, is not strange, for nobody takes noon to stand above morning.

Question: Take one of the examples. What are its levels, and why is the return surprising and not merely circular?
A good answer covers:
- An order is named in which one thing stands above another: higher and lower keys, what draws and what is drawn, a system and statements about the system.
- Each single step respects the order, so that the oddity can't be pointed to at any one place.
- The return breaks an expectation which the order itself creates; without it there is only a cycle.
Hint: In the picture of the two hands, cover one of them. What is left to wonder at?

Objection: The examples may share no more than a name. The canon returns because we hear notes an octave apart as the same, the stairs deceive the eye, and in Gödel's theorem nothing deceives anybody.
Reply: Hofstadter could say that the book sets out to measure just these differences. In Chapter XX he asks what untangled level lies beneath a loop, and the answers differ from case to case.

### Idea: Banning self-reference {#types}

Text: Hofstadter rejects the cure for the paradoxes that Russell and Whitehead built into Principia Mathematica (1910-1913). Russell had found that the set of all sets which are not members of themselves contradicts itself. The theory of types therefore puts sets on levels, so that none can contain itself. To stop the liar as well, statements have to be ordered in the same way, each speaking only of lower ones. Hofstadter grants that this keeps the known paradoxes out, but for language he finds it hardly bearable: a remark about all sentences, or about the theory of types itself, would have no level to stand on, and harmless talk is forbidden together with the liar. Gödel then showed that self-reference had not been kept out either. It came back by way of statements about numbers, without any contradiction.

Question: What should a cure for the paradoxes forbid? Look for a rule that stops the liar sentence and leaves harmless self-reference alone, and test it.
A good answer covers:
- There are cases on both sides: a sentence that calls itself false, and one that says truly how many words it has.
- Self-reference alone makes no paradox; an unrestricted notion of truth or falsity has to come in as well.
- Any proposed rule must also be asked what else it forbids, and whether it can itself be stated without breaking it.

Objection: Russell did not mean types as an emergency measure. He held that a totality can't have members that are defined only by way of the totality. What the theory forbids was then never a thought at all, however much it looked like one.
Reply: Hofstadter could ask why we understand the forbidden sentences so well. And a principle about all levels at once seems to need a place on no level, which is what it forbids.

### Terms

- **strange loop**: a movement through the levels of a hierarchy that ends where it began
- **tangled hierarchy**: a system in which strange loops occur
- **Epimenides paradox**: his name for the liar paradox, a statement that calls itself false

### Connects with

- #mumon: where Gödel's sentence is explained for the first time
- #strange-loops: where the loop is applied to the self
- #ai-prospects: what has to be added to rules before they are flexible

### Essay questions

- The parts of a brain follow fixed laws, and we are flexible. Does it follow that a system of rules can be flexible? Say what is meant by "rule" in each case.
- Is the order of levels in a strange loop found in things, or put there by whoever describes them?
- Can a theory that says something about all theories be one of them? Compare Russell's types with a philosophical claim that is meant to hold for every claim.

## Chapter I: The MU-puzzle {#mu-puzzle}

Place: Dialogue "Three-Part Invention"; Chapter I

Read: The dialogue brings Achilles, the Tortoise and Zeno together, three voices as in Bach's keyboard pieces of that name. Zeno argues that nothing moves, and a Zen story about a flag in the wind is woven in. Then work on the puzzle for a quarter of an hour on paper before you read past it, and watch when you stop applying rules and begin to think about them.

### Argument

1. A formal system has starting strings, its axioms, and rules for making new strings.
2. The strings that can be made are its theorems, whatever they may mean.
3. A machine can apply the rules for ever without noticing anything.
4. A person notices patterns and begins to think about the system instead of in it.
5. Making theorems one by one can show what is a theorem, but not what isn't.
6. For that one has to reason about the system; a test that does it for every string is a decision procedure.

### Idea: Working in the system and thinking about it {#outside}

Text: Hofstadter uses a small puzzle to separate two things a mind can do with rules: work inside a system, and step outside and think about it. In the MIU-system one starts with `MI` and may (1) add `U` to a string that ends in `I`, (2) double whatever follows the `M`, (3) put `U` in place of three `I` in a row, (4) drop two `U` that stand together. No rule takes away fewer than three `I`. Can `MU` be made? Whoever tries for a while asks whether it can be done at all, and that is no longer a move in the game. For Hofstadter it belongs to intelligence that one can leave off in the middle and notice regularities in what one has been doing. He is careful to add that a machine can be made to notice some things, and that people often fail to.

Question: Derive `MUIU` from `MI`, and watch yourself while you do it. Which of your thoughts were steps in the system, and which were about it?
A good answer covers:
- A derivation, for instance `MI`, `MII`, `MIIII`, `MUI`, `MUIU`, with the rule used at each step.
- Choosing a goal, working backwards and giving up a line are not moves of the system; no rule mentions them.

### Idea: Theorems and tests {#decision}

Text: Hofstadter keeps apart two questions about a formal system: how its theorems are made, and how to tell whether a given string is one. A theorem here is any string that can be reached from the axioms by the rules; it need not be true, or say anything. Whoever works through all derivations in order of their length will meet each theorem at some time. A string that has not come up so far may come up tomorrow, or never, and waiting does not tell which. A decision procedure is a test that ends after finitely many steps with "yes" or "no" for every string. For axioms such a test is always required, since otherwise one could not even say where the system starts. For theorems there may or may not be one.

Question: Why is a list that will in the end contain every theorem still no answer to the question whether a given string is a theorem?
A good answer covers:
- If the string is on the list the search finds it; if it isn't, the search never ends, and no moment says so.
- A test must also settle the negative case in finitely many steps.
Hint: You wait for a friend who may have said that he will come, without a time. When do you know that he won't?

### Terms

- **formal system**: strings of signs, some of them given as axioms, with rules for making new ones
- **theorem**: a string the rules can produce; in ordinary mathematics the word also implies truth, here it doesn't
- **decision procedure**: a test for theoremhood that always ends with an answer
- **M-mode, I-mode, U-mode**: working mechanically, working with intelligence, and the way of Zen, which refuses the question

### Connects with

- #figure-ground: why a list of the theorems is not a list of the rest
- #mumon: the solution of the puzzle, and what it has to do with Gödel

### Essay questions

- Is there a difference in kind between following a rule and understanding it? Use your own work on the puzzle as evidence.
- Zeno proves that motion is impossible, and we go on walking. What does it take to refute a proof: another proof, a wrong premise, or the fact that the conclusion is false?

## Chapter II: Meaning and Form in Mathematics {#meaning-form}

Place: Dialogue "Two-Part Invention", which is Lewis Carroll's "What the Tortoise Said to Achilles" (1895); Chapter II

Read: The dialogue is not by Hofstadter: Carroll wrote it for the journal Mind. Watch what the Tortoise grants and what he asks for next. In the chapter, write down five theorems of the pq-system before you read what they mean.

### Argument

1. The pq-system has rules about hyphens, p and q that say nothing about meaning.
2. Its theorems match true additions, sign by sign and step by step.
3. Such a match between two structures is an isomorphism.
4. When we notice it, the signs acquire meaning for us.
5. Meaning seen in this way may not change the rules: in a formal system it stays passive.
6. Whether a part of the world is mirrored by a system has to be found out; it can't be assumed.

### Idea: Meaning by isomorphism {#isomorphism}

Text: Hofstadter's first thesis about meaning is that signs get it when we notice an isomorphism between a system of signs and something else. In the pq-system `--p---q-----` is a theorem and `--p---q------` isn't. One sees that theorems correspond to true additions if p is read as "plus", q as "equals" and each group of hyphens as a number. An isomorphism here is a mapping in which parts correspond to parts and the role of a part in one structure corresponds to its role in the other. Meaning therefore has two sides. The match of the structures is there whether anyone looks or not; the meaning arises when someone sees it. One could also read p as "horse" and q as "happy", but then nothing corresponds to the difference between theorems and other strings, and Hofstadter calls such a reading meaningless.

Question: What makes "plus" a better reading of p than "horse"? Say what a reading must achieve, and who or what decides whether it has.
A good answer covers:
- Under the good reading theorems come out as true statements and other well-formed strings as false ones; under the other, nothing separates them.
- Whether the match exists does not depend on us; that we look for it, and know addition already, does.

Objection: M. H. A. Newman argued against Russell in 1928 that sameness of structure alone says next to nothing. Among any things, if there are enough of them, some relations will have the structure in question. So isomorphisms are too cheap to be the source of meaning.
Reply: Hofstadter could answer that not every mapping that exists counts. What counts is a match with relations we already grasp, simple enough to be noticed. But then much of the work is done by us, and Chapter VI has to face this.

### Idea: Passive meaning {#passive}

Text: Meaning in a formal system is, in Hofstadter's word, passive. It is something we see in strings that the rules have made, and it gives nobody the right to add a string because what it says is true. That one and two and three are six doesn't make `-p--p---q------` a theorem; it isn't even well-formed, for the rules allow only one p. In a natural language it is the other way round. Whoever learns a meaning gains new things to say, and meaning helps to shape the rules themselves. The same theorems also fit if p is read as "equals" and q as "taken from", so that two equals three taken from five. Neither reading is the real one. A formal system may carry several meanings, and that will be decisive when statements of arithmetic turn out to be readable as statements about arithmetic.

Question: Why would a formal system lose its use if meaning were allowed to guide its rules?
A good answer covers:
- Whether a derivation is correct could no longer be checked by its form alone, and this check was the purpose of making the system formal.
- Our understanding might be wrong, and the system could no longer show us that it is.

### Idea: What the Tortoise said {#tortoise}

Text: Carroll's dialogue shows that a rule of inference can't be replaced by one more premise. The Tortoise grants A and B but not that Z follows. Asked to grant as well that if A and B are true then Z is true, he does so, has it written down as C, and asks what compels him now. It fits here because a formal system must have rules, which are applied, and not only axioms, which are written down. In Chapter VII Hofstadter comes back to it: at some point reasoning has to be done, and no justification of it on paper can take its place.

Question: What exactly is the mistake Achilles makes when he writes down C?
A good answer covers:
- He treats the passage from premises to conclusion as one more thing to be accepted as true.
- Believing a conditional and drawing a conclusion are of different kinds; no number of the first adds up to the second.

### Terms

- **interpretation**: the assignment of meanings to the signs of a system
- **passive meaning**: meaning that may be read off a system but has no say in its rules

### Connects with

- #location-of-meaning: whether the meaning is in the signs, in the reader or in both
- #propositional: where the Tortoise's demand returns
- #mumon: a second meaning in strings that already had one

### Essay questions

- If two readings fit a system equally well, is there any sense in asking what it is really about? Then ask the same of a language, and of a brain.
- Euclid's proof that there is no greatest prime speaks of infinitely many numbers in finitely many steps. What do we rely on when we accept such a step?

## Chapter III: Figure and Ground {#figure-ground}

Place: Dialogue "Sonata for Unaccompanied Achilles"; Chapter III

Read: In the dialogue we hear only one end of a telephone call, as Bach's sonatas for a single violin let the listener supply the harmony. Reconstruct what the Tortoise says. You are then working with a ground that is fixed by its figure, and the chapter asks whether that always succeeds.

### Argument

1. In some drawings the background is a figure in its own right, in others only what is left over.
2. The theorems of a formal system are a figure, the other strings their ground.
3. Composite numbers can be produced by rules; primes are at first only the rest.
4. To forbid what the rules produce is not itself a rule of production.
5. For primes a direct system can be found.
6. But there are formal systems whose non-theorems are not the theorems of any system.

### Idea: A ground that is no figure {#ground}

Text: The main claim of this chapter is that a set can have a form while its complement has none. There are formal systems whose theorems can be listed by rules, though no formal system whatever lists exactly the strings that are not theorems. In technical terms, some recursively enumerable sets are not recursive. A set is recursively enumerable if a mechanical process lists its members, in any order and perhaps for ever. It is recursive, or decidable, if a process tells of everything, after finitely many steps, whether it belongs. The two are linked by a theorem: a set is decidable exactly when both it and its complement can be listed. In one of Escher's plane-fillings the spaces between the birds are birds again. With theorems this can fail: the rest is perfectly determined, and still no rule of its own brings it forth.

Question: Why would it be enough for a decision procedure if both the theorems and the non-theorems could be listed?
A good answer covers:
- One lets both lists run at once, and each string must turn up in one of them after finitely many steps.
- So if there is no decision procedure, at least one of the lists is impossible.
- Since theorems can always be listed, it is the list of the non-theorems that must be missing.

### Idea: Saying what something is not {#negative}

Text: Hofstadter uses the prime numbers to show the difference between a description by exclusion and a rule of production. The tq-system, a relative of the pq-system for multiplication, easily yields a system for composite numbers: if x times y is z, and both are greater than 1, then z is composite. Now one would like to say that whatever is not composite is prime. But "is not a theorem" is no property a rule of the system can look at, because the rules work on strings that are there and not on the absence of strings. So the primes are for the moment only ground. Hofstadter then gives a system that makes the primes a figure. It builds up, step by step, the positive fact that no smaller number above 1 divides a given number.

Question: A rule says: "x is a theorem of the new system if x is not a theorem of the old one." What is wrong with it as a rule of a formal system?
A good answer covers:
- A rule must be applicable by looking at strings already made; that a string will never be made can't be seen on any of them.
- To apply it one would need a test for the old system, or a separate way of listing its non-theorems, and there may be neither.

Misreading: The chapter is taken to say that negative facts can't be proved. That 7 is not composite can be proved very well, by trying the smaller numbers. What can fail is one system that catches all the negative cases of a given kind.

### Terms

- **recursively enumerable**: such that a mechanical process lists all members and nothing else
- **recursive**: such that a mechanical test decides for everything whether it is a member

### Connects with

- #bloop: where it is shown that there are questions no test decides
- #undecidable: TNT, whose theorems can be listed and whose non-theorems can't

### Essay questions

- Are there things in metaphysics that we know only as ground, as what is left when everything definite is taken away? Consider nothing, chance, or the freedom of the will.
- Is the absence of something ever a fact of its own, or only the failure of other facts to hold?

## Chapter IV: Consistency, Completeness, and Geometry {#consistency}

Place: Dialogue "Contracrostipunctus"; Chapter IV

Read: The Tortoise tells how he broke the Crab's record players one after another. The dialogue also hides something in its wording. Its title joins "contrapunctus" and "acrostic", so look at first letters, and read some of them backwards. The chapter explains what is hidden. In the history of geometry that follows, look for the moment when someone proves something new and does not believe it.

### Argument

1. The record players stand for formal systems, the records for strings.
2. One that can play everything can also play what destroys it.
3. In geometry, theorems that seemed absurd became sense when "line" was read in a new way.
4. So undefined terms get their meaning from the system in which they stand.
5. Whether a system is consistent depends on how it is read.
6. Completeness too is measured against a reading: that all truths it can express are theorems.

### Idea: A record for every player {#record-players}

Text: The story of the record players is Hofstadter's first picture of Gödel's theorem. The Crab wants a player that can reproduce any record. For each player there is a record whose sounds, when that player reproduces them faithfully, shake it to pieces. So every player fails: the weak ones do not play everything, and the strong ones can play what breaks them. Players correspond to formal systems, fidelity to their strength, and the record to a string which speaks, in code, of the system in which it is to be proved. Two ways of hearing a record make this possible: as music, and as vibrations that act on the very thing that plays it.

Question: Where does the comparison between record players and formal systems hold, and where does it stop?
A good answer covers:
- It holds in the main point: what makes the system strong enough is what makes the harmful record possible, and a new system has a new one.
- It holds for the two levels: the same thing is content to be reproduced and an event that concerns the player.
- It stops at the result: a player is destroyed, while a consistent system stays whole and simply doesn't prove the string.

### Idea: Undefined terms {#undefined}

Text: Hofstadter takes from the history of geometry that the basic words of a theory get their meaning from the theory, and that it may be another meaning than the one we had in mind. For two thousand years people tried to derive Euclid's fifth postulate, on parallels, from the others. Saccheri, in the eighteenth century, denied it in order to find a contradiction, derived strange theorems, and rejected them because they went against what a straight line is. About a hundred years later Bolyai and Lobachevsky accepted such theorems as a geometry of its own. If "line" keeps its everyday sense, many of these theorems are false. If it means whatever satisfies the postulates, they are true of something. Saccheri's mistake, in Hofstadter's account, was to hold on to the old meaning while he changed the rules.

Question: Saccheri said that his results were against the nature of the straight line. What would have to be true for him to be right?
A good answer covers:
- There would have to be a nature of the straight line that we grasp before and apart from any set of postulates.
- It would have to be definite enough to decide about parallels, which no drawing and no intuition follows to infinity.
- If the postulates only lay down what we call a line, his results describe another kind of thing and are against nothing.

Objection: Frege objected to Hilbert, in letters of 1899 and 1900, that axioms can't define their own terms. An axiom is a true thought, and a thought must already have content. If "line" changes its meaning, one is simply speaking of something else.
Reply: Hofstadter could accept the last sentence: of something else, yes, and that is the discovery. Frege's demand fits a science with one subject. A formal system has a form that several subjects can share.

### Idea: Consistent for whom? {#reading}

Text: For Hofstadter the signs alone do not settle whether a formal system is consistent; it depends on how they are read. He adds a new stock of axioms to the pq-system, and `-p-q-` becomes a theorem. Read with "equals", it says that one plus one is one, and the system contradicts what we know. Read q as "is greater than or equal to", and every theorem is true again. Completeness is also relative to a reading: a system is complete if every truth it can express is a theorem, and under the new reading the system is incomplete, because it can now express truths it doesn't prove. Logicians today distinguish more. That all theorems are true under a reading is called soundness. Consistency in the usual sense, that no statement and its negation are both theorems, can be stated about the strings alone, once a sign is fixed as "not". Gödel's theorems are usually put with this second notion.

Question: Is a contradiction a fault in the signs or in the way we read them? Use the changed pq-system, and then a case in which changing the reading is of no help.
A good answer covers:
- In the pq-system the clash arises between the theorems and the meaning "equals"; nothing in the strings forbids them to stand together.
- If a system has a sign for "not" and proves both a string and its negation, a new reading saves it only by giving up that sign's meaning.
- So some meanings, above all those of the logical words, are presupposed when we ask about consistency.
Hint: Two witnesses contradict each other, until it turns out that they speak of two different evenings. When does this way out fail?

### Terms

- **consistency**: here, that the theorems all come out true, or at least compatible, under a reading
- **completeness**: that every true statement which can be expressed in the system is a theorem

### Connects with

- #undecidable: a system of arithmetic that splits as geometry did
- #self-rep: the same story as a picture of viruses and cells

### Essay questions

- Hofstadter asks whether mathematics, and number theory in particular, must be the same in every conceivable world. What would a world have to lack for its inhabitants to count otherwise than we do? Or is it only that we can't describe one?
- If undefined terms mean whatever satisfies the theory, what does "exist" mean in a metaphysical theory in which it is an undefined term?

## Chapter V: Recursive Structures and Processes {#recursion}

Place: Dialogue "Little Harmonic Labyrinth"; Chapter V

Read: In the dialogue stories lie inside stories, and the characters go down into them and come up again. Count the levels, and check at the end whether all of them have been closed. In the chapter the transition networks can be skimmed. Read the last parts, on particles, copies and unpredictability, with care.

### Argument

1. Recursion is nesting: a structure contains simpler structures of the same kind.
2. It is not a circle, because at some point there is a case that needs no further one.
3. To come back up, one has to remember where one left off.
4. Sentences, programs, series of numbers and pieces of music are built in this way.
5. Perhaps matter is too: no particle can be described apart from the others.
6. Simple recursive rules can produce what nobody foresees.

### Idea: Nesting without a circle {#bottom}

Text: Hofstadter explains recursion as a thing's containing simpler versions of itself, and insists that this is not circular. A definition is circular if one needs the very case in question in order to apply it. It is recursive if each case leads to simpler ones and at least one is settled directly: the process bottoms out. That a sentence may contain a sentence is harmless, because in the end there is one that contains none.

Question: Someone defines who a person is by his relations to other persons, and each of these again by relations to others. Is this circular, recursive, or neither?
A good answer covers:
- It would be recursive only if each step led to something simpler and some case needed no relation to a further person.
- In a finite group the steps must at some time come back to a person already passed, and then the definition is circular as a procedure.
- It may still describe a whole that is fixed all at once by its relations; but then it isn't a way of finding out, step by step, who anyone is.
Hint: Take a village of three people and carry the definition out.

Objection: That something must bottom out is a demand on definitions and not on the world. If things depended on one another without end or in a ring, it would only follow that we can't define them step by step.
Reply: Hofstadter leaves room for this. He describes systems without a top, in which procedures call one another, and particles that involve one another. Such things, he could say, have to be grasped as a whole.

### Idea: The same thing in many copies {#sameness}

Text: Hofstadter draws a question about identity from recursion: what makes things the same, if no two of them agree in every detail? In particle physics an electron on its way gives off photons and takes them back, these turn for a moment into other particles, and so on. An electron without all this is never met with, so that to say what one particle is, one has to bring in the others, nested ever deeper. Escher's Fish and Scales, and a graph from Hofstadter's own work in physics, contain distorted copies of themselves within themselves. What links such copies, or any two butterflies, is in his view that parts answering to each other do the same work, while sizes and angles may differ. This is visible only on an abstract level, and he believes that the ability to see it has much to do with intelligence.

Question: What stays the same when a pattern contains copies of itself and every copy is distorted?
A good answer covers:
- The relations between the parts and the way they are nested, and not their sizes or places.
- The sameness is visible on one level of description and disappears on a finer one.
- Someone or something has to settle which differences count, and it has to be said whether the pattern itself does so.

Objection: Nelson Goodman argued in 1970 that any two things are alike in some respect, so that "similar" says nothing until the respect is named. "The same on an abstract level" seems to name none.
Reply: Hofstadter returns to this in Chapter XIX. There the respects are not picked one by one. A network of concepts decides which of them can slip and which hold.

### Terms

- **recursion**: definition or construction of something by way of simpler cases of the same kind
- **stack**: the ordered memory of the levels one has left and must return to

### Connects with

- #figure-ground: where "recursive" means decidable
- #strange-loops: recursion returns to the level it left; a strange loop arrives at its starting level by leaving it
- #ai-prospects: how a common skeleton is found

### Essay questions

- Must dependence bottom out? Compare recursion with the claim that there has to be something fundamental on which everything else rests.
- A rule of one line can produce a series for which nobody knows a shorter way than to compute it. What follows for the question whether a determined will can be free?

## Chapter VI: The Location of Meaning {#location-of-meaning}

Place: Dialogue "Canon by Intervallic Augmentation"; Chapter VI

Read: In the dialogue one record gives two different melodies on two players, and the second is the first with its intervals stretched, as in the kind of canon named in the title. Ask where each melody is. In the chapter note what speaks against the view that all meaning is put in by the reader.

### Argument

1. A record is silent without a player, and DNA does nothing without a cell.
2. So the meaning may seem to lie in what does the decoding.
3. But if every message needed another that explains it, nothing would be understood.
4. Brains decode without being told how.
5. A meaning is in a message as far as any intelligence would be led to it.
6. Every message has three layers: that it is one, how to read it, and what it says.

### Idea: What carries and what reveals {#revealer}

Text: Hofstadter asks where the information is when one thing carries it and another brings it out: in the record or the player, in the DNA or the cell. One view puts everything into the bearer. The opposite view makes the bearer a mere trigger, like the button on a jukebox, which sets off a song stored elsewhere. Hofstadter asks how much structure each side contributes. A button has nothing of the structure of the song, while groove and music correspond part for part, though the correspondence is hidden. Between DNA and the finished organism it is so roundabout that nobody could read it off, and an immense chemical surrounding has to be supplied. So the answer is a matter of degree.

Question: You say a name, and your friend tells a long story. Was the story in the name? Then ask in the same way whether an animal is in its DNA.
A good answer covers:
- The name only sets the story off; nothing in its structure corresponds to the parts of the story.
- In DNA there are such correspondences, for instance between the order of its bases and the order of the parts of a protein.
- Without the cell nothing happens, so one has to say why one contribution counts as the message and the other as the means.

### Idea: Three layers of a message {#layers}

Text: Hofstadter distinguishes three layers in a message. The frame message says that something is a message at all. The outer message tells how to decode it. The inner message is what is to be conveyed. The outer message can't be given to the reader in the same code, since he would need the key in order to read it; it has to show itself in the form of the thing, as the regular pattern of an unknown script does. Here the Tortoise's regress comes back. If one needed for every message a second one that says how to understand it, no message would ever be understood. Hofstadter's way out is that at the bottom no message is needed. A brain is a physical thing and reacts to patterns because of the way it is built.

Question: Why can the outer message not simply be enclosed as a second letter, and what takes its place?
A good answer covers:
- The second letter would have to be decoded too, so the question returns with it.
- Its place is taken by a form that stands out, so that a reader can guess at the code and test the guess.

Objection: Kripke, in a book on Wittgenstein (1982), argued that facts about how I am disposed to react do not settle what I ought to say. That a brain reacts in a certain way would then not show that it reads correctly.
Reply: Hofstadter could answer that right and wrong show themselves in the result: a wrong decoding leaves disorder, the right one brings out more order than chance explains. That makes correctness a matter of degree.

### Idea: Meaning in the thing itself {#intrinsic}

Text: Hofstadter's conclusion is that a message contains its own meaning as far as intelligent beings of any origin, given time, would come to the same reading of it. He compares this with weight and mass. The weight of a body changes from planet to planet, while its mass stays the same. If meaning depended on each reader it would be like weight. But if intelligence is a natural phenomenon that arises in different places and finds the same patterns, meaning is more like mass, and to deny it because other brains might differ from ours would be a kind of chauvinism. His test case is a record sent into space. Music by Bach would betray much of its order from within. A piece by John Cage, put together by chance, would hardly do so, since its point lies in its relation to our history of music.

Question: Name something whose meaning any intelligence could find, and something whose meaning only insiders can. What makes the difference?
A good answer covers:
- Order, repetition and proportion can be found in the thing itself.
- Reference to particular persons, events or customs can't be found in it without knowledge from outside.
- Most human messages have a share of both, so that "in the message or in the reader" is too simple a choice.

Objection: Putnam argued in 1975 that patterns in signs and heads do not settle what a word refers to. On a planet like ours with another liquid in place of water, the same words and thoughts would be about something else. Structure alone never fixes meaning.
Reply: Hofstadter could limit his claim to the structure in a message, and grant that reference to a particular thing needs some contact with it. What he calls meaning is then one part of what we usually mean by the word.

### Terms

- **frame, outer and inner message**: that there is a message, how it is to be read, and what it says

### Connects with

- #meaning-form: meaning as a match of structures
- #self-rep: DNA as a message that is both read and copied
- #ai-retrospects: whether a program can be the kind of reader that is needed here

### Essay questions

- If no intelligent being had ever existed, would there be meaning in anything? Say which sense of meaning your answer needs.
- Is a work of art more like Bach's record or more like a trigger? Choose one work and say what in it any intelligence could find.

## Chapter VII: The Propositional Calculus {#propositional}

Place: Dialogue "Chromatic Fantasy, And Feud"; Chapter VII

Read: The Tortoise refuses the plainest rules about "and"; try to convince him. In the chapter learn the fantasy rule and carry out one short derivation yourself; the longer ones can be skipped. The exchange between Prudence and Imprudence, and the pages on contradictions, are what matters for philosophy.

### Argument

1. The words and, or, not and if-then can be governed by rules of form alone.
2. The fantasy rule lets us suppose something and see what would follow.
3. The theorems are then exactly the strings that are true by their logical form.
4. This can be proved, but only with the kind of reasoning that is in question.
5. At some point justification ends and use begins.
6. From a contradiction the calculus derives everything, and people do not reason like that.

### Idea: The rules for "and" {#and}

Text: Hofstadter asks whether rules of form can say what "and", "or", "not" and "if" mean. His propositional calculus has no axioms, only rules. From two theorems x and y one may form `<x∧y>`, whatever they are about. No rule mentions a meaning, and yet if the sign ∧ is read as "and", every theorem comes out true, and every string that is true by its logical form alone is a theorem. The Tortoise in the dialogue will not be bound by such rules. One can't prove to him that he is wrong. One can say only that he does not use "and" as we do.

Question: Do the rules for "and" describe a meaning which the word already has, or do they give it one?
A good answer covers:
- If they describe it, they can be right or wrong, and we must have understood the word before.
- If they give it, whoever rejects them makes no mistake but speaks of something else.
- Each answer has its price: the first leaves open where the understanding comes from, the second lets any set of rules make a word.

Objection: Arthur Prior invented the word "tonk" in 1960, with rules that lead from any statement to any other. If rules were enough to give a meaning, "tonk" would have one.
Reply: Hofstadter could say that rules alone never were enough. There must be a reading under which the theorems come out true, as in Chapter II, and for "tonk" there is none.

### Idea: Where justification ends {#trust}

Text: Hofstadter lets two characters dispute whether the propositional calculus needs a proof of its consistency. The proof exists and is short: every theorem is true in all possible cases, so a string and its negation can't both be theorems. But whoever gives it argues with "and", "if" and "every", and so relies on reasoning of the kind he wants to secure. Hofstadter concludes that the defence of one's own reasoning has to stop somewhere, and that what is left there is trust. For this small calculus the circle hardly troubles anyone. It becomes serious with arithmetic, where one had hoped to secure strong methods by weaker ones.

Question: Is a proof worthless if it makes use of what it is meant to defend?
A good answer covers:
- It can't convince anyone who doubts just these steps.
- It can explain to those who already reason in this way why the rules work, and to explain is not the same as to convince.
- What it uses may be much less than what it secures, and then something has been gained.

Objection: If trust has the last word, every practice can appeal to it, and someone might trust the flight of birds as we trust logic.
Reply: Hofstadter could say that this trust isn't chosen. Whoever doubts a rule of logic uses logic in doubting, while the flight of birds can be dropped. This shows what we can't do without, and not yet that it is true.

### Terms

- **propositional calculus**: the rules for whole statements joined by "and", "or", "not" and "if ... then"
- **fantasy rule**: the rule that turns "y follows if one supposes x" into the theorem "if x then y"

### Connects with

- #meaning-form: Carroll's dialogue
- #tnt: the same question for arithmetic

### Essay questions

- In this calculus every statement follows from a contradiction. A person who finds that two of his beliefs conflict goes on thinking. Should logic be changed for that reason, as some logicians have proposed, or is logic not a theory of how we think?
- Can two people disagree about logic, or do they only use words differently?

## Chapter VIII: Typographical Number Theory {#tnt}

Place: Dialogue "Crab Canon"; Chapter VIII

Read: Read the dialogue forwards and then from the end: the second half repeats the lines of the first in reverse order with the speakers exchanged, as one voice runs backwards in a crab canon by Bach. It also speaks of such a canon, and so, without saying it, of itself. In the chapter translate some simple statements into TNT on paper.

### Argument

1. TNT is a formal language for whole numbers, with signs for zero, successor, plus and times.
2. Five axioms and some rules yield its theorems.
3. Without one more rule it proves every case of some laws but not the laws.
4. The missing rule is mathematical induction.
5. With it TNT has the strength of Peano's arithmetic.
6. Hilbert hoped to prove such systems consistent and complete by modest means.

### Idea: Every case, but not the law {#omega}

Text: Hofstadter shows that a system may prove a law for each single number and still not prove the law. Without the rule of induction TNT yields `(0+0)=0`, `(0+S0)=S0`, `(0+SS0)=SS0` and so on, but not `∀a:(0+a)=a`, which says it of every number at once. He calls such a system ω-incomplete; omega stands for the whole series of numbers. The law is undecidable there, so one could add it or its negation. With the negation the system would claim that some number breaks the law, while proving of every single number that it does not. That is no contradiction in the strict sense. It is called ω-inconsistency. The rule of induction closes this gap. Chapter XIV shows that others remain.

Question: What is missing between "for every number there is a proof" and "there is a proof for every number at once"?
A good answer covers:
- In the first case there are infinitely many proofs, and no single one contains them all.
- To go from the first to the second one has to reason about these proofs, and that happens outside the system.

Misreading: ω-incomplete is taken to mean the same as incomplete. Incomplete: some sentence can be neither proved nor refuted. ω-incomplete: all cases of a law are theorems and the law is not. A system could have the second fault without the first, but only if it refuted the law, and then it would be ω-inconsistent.

### Idea: Securing arithmetic {#hilbert}

Text: Hilbert's programme, as Hofstadter tells it, was to prove the strong systems of mathematics consistent by means that nobody doubts. The axioms of TNT look plain enough, but sets had seemed plain too until Russell found his paradox. To prove TNT consistent with the whole strength of TNT would be to vouch for oneself, so the means had to be weaker: simple, finite reasoning about strings. At the end of the chapter Hofstadter says that Gödel destroyed this hope, and puts it as if whatever proves TNT consistent had to be at least as strong as TNT. That is rough. Exactly speaking, such a proof must use something that goes beyond TNT at some point, but it need not contain all of TNT. Gerhard Gentzen gave one in 1936 that joins very elementary reasoning to a single strong principle, induction along a certain infinite ordering.

Question: Can a proof of consistency give us a confidence that we did not have before?
A good answer covers:
- If its means are weaker than the system, it can: trust in the strong is brought back to trust in the weak.
- If it needs a principle which the system lacks, the trust moves to that principle, and one must ask how evident it is.

### Terms

- **TNT**: Typographical Number Theory, his version of Peano's arithmetic
- **quantifiers**: the signs `∀` (for every) and `∃` (there is)

### Connects with

- #undecidable: what happens if one adds the negation of a true sentence
- #mumon: where TNT begins to speak of itself

### Essay questions

- Is the principle of induction a truth about numbers, or part of what we mean by "number"?
- The "Crab Canon" shows something about itself that it doesn't say. Can a philosophical text do this, and is anything claimed in it that way?

## Chapter IX: Mumon and Gödel {#mumon}

Place: Dialogue "A Mu Offering"; Chapter IX

Read: In the dialogue Achilles for once is the teacher. He explains Zen stories and an art of turning them into folded strings, whose shape is meant to tell genuine ones from others. The second half of the chapter is the first full account of Gödel's proof. Read it twice, and put the steps in your own words before you go on.

### Argument

1. Zen uses words to lead beyond words and their divisions.
2. In the MU-puzzle the number of I is never divisible by three, so `MU` can't be made.
3. Thus a question about strings is settled by arithmetic.
4. Every formal system can be coded in numbers in this way, TNT too.
5. So TNT, which speaks of numbers, can speak of TNT.
6. There is a string G of TNT that says in code that G is not a theorem of TNT.
7. If TNT proves nothing false, G is true and unprovable in TNT.

### Idea: Unasking the question {#zen}

Text: Hofstadter uses Zen as a picture of the limits of systems, and not as a doctrine. As he describes it, Zen struggles against dualism, our habit of cutting up the world with concepts, and so against words, which do the cutting. But it has only words to struggle with, and hence its stories, the koans, seem senseless or contradictory. In one of them Joshu is asked whether a dog has Buddha-nature and answers MU. Hofstadter reads this as neither yes nor no: the question is to be unasked, because it rests on something false. What he takes from it is a parallel. Any system of words or rules leaves something outside, and to try to catch that as well leads to a new system with a new outside. The parallel is not a proof.

Question: When is it right to reject a question instead of answering it, and how can this be told from dodging it?
A good answer covers:
- Some questions presuppose something false, and then both answers would accept it.
- Whoever rejects a question should name the presupposition and say why it fails.

### Idea: Strings as numbers {#numbering}

Text: Hofstadter shows with the MIU-system how talk about strings becomes talk about numbers. Write 3 for `M`, 1 for `I` and 0 for `U`. Then `MI` is 31, `MU` is 30, and each rule becomes an operation of arithmetic. Which numbers can be reached from 31 by these operations is a question of number theory, and it has the same answer as the question which strings are theorems. This method, Gödel numbering, works for every formal system, because what depends on the shape of signs can be mirrored in digits. So "`MU` is a theorem" is also a statement of arithmetic, and TNT can express it. It is a false one. The string starts with one I; doubling that number, or taking three away, never leads to a multiple of three. But `MU` would need zero of them, and zero is a multiple of three.

Question: In what sense is the number 30 "about" the string `MU`?
A good answer covers:
- The code keeps everything that matters: 30 can be reached from 31 exactly if `MU` can be made from `MI`.
- The facts about the numbers hold whether or not anybody knows the code; that they tell us about strings depends on the code.
Hint: Which operation on numbers corresponds to adding `U` to a string that ends in `I`?

Misreading: Gödel numbering is taken for a trick that one could forbid. But nothing in arithmetic marks off the numbers that serve as codes. To be rid of them one would have to weaken arithmetic itself.

### Idea: A sentence about itself {#g}

Text: Gödel's sentence, which Hofstadter calls G, is a string of TNT with two readings. Read directly, it says that there is no whole number with a certain arithmetical property. Read through the code, it says that G is not a theorem of TNT. This takes two steps. TNT's strings are given numbers, so that TNT can speak of TNT; and one string is built in such a way that the number it speaks of is its own. The difference from the liar is decisive. The liar speaks of its own falsity and leads to a contradiction whatever one assumes. G speaks of its own unprovability. If G were a theorem it would be false, and TNT would prove something false. If TNT proves nothing false, G is no theorem; and as that is what G says, G is then true.

Question: In what sense does G speak of itself? Compare it with a person who says "I".
A good answer covers:
- Read directly, G mentions numbers only; it describes one, and this happens to be its own code.
- The reference runs through a code and a description and not through a word like "this" or "I".
- Someone could understand all that G says about numbers and not notice that it is about G. A person who says "I" can hardly fail in this way.

Objection: Many logicians insist that G is only equivalent, provably so, to the statement that G is unprovable. That two statements stand or fall together doesn't make one of them be about the other.
Reply: Hofstadter could answer that the match between strings and numbers holds in every detail, and that by his account in Chapter II such a match is what meaning consists in. Whoever finds this too weak is doubting that account.

### Idea: What the theorem says and what it doesn't {#limits}

Text: Gödel's theorem says that every consistent system of a certain kind leaves some truth of arithmetic unproved. It does not say that there is a truth nobody can prove. G can't be proved in TNT. In TNT with G as a further axiom it has a proof of one line, and this new system has an unprovable sentence of its own. Nor does the theorem make truth relative; it shows that what a system proves falls short of what is true. And it has conditions. A mechanical test must recognise axioms and proofs, the system must contain enough arithmetic, and it must be consistent, for an inconsistent one proves everything. A theory of addition without multiplication is complete and decidable.

Question: "Gödel proved that there are truths which no one can ever prove." Correct this sentence until it is true.
A good answer covers:
- The system has to be named: for each system of this kind there is a truth of arithmetic which that system does not prove.
- "Every" and "some" have changed places. The theorem doesn't give one truth that escapes all systems.
- The conditions belong to it: consistent, with axioms that can be recognised mechanically, and with enough arithmetic.
Hint: Compare "Everybody has a mother" with "There is a mother whom everybody has".

### Terms

- **Gödel number**: the number that stands for a string in a fixed code
- **MU**: here the answer that takes back the question; also the string of Chapter I

### Connects with

- #mu-puzzle: the puzzle, now solved from outside
- #undecidable: how G is built, and what happens if one denies it
- #self-rep: a second code, between the letters of DNA and the parts of proteins
- #strange-loops: whether an "I" refers to itself in the way G does

### Essay questions

- Is being about something a matter of matching structures? Use G as the test case.
- Truth goes beyond proof in every system of this kind. Does it follow that truth is something over and above all possible proof?

## Chapter X: Levels of Description, and Computer Systems {#levels}

Place: Dialogue "Prelude ..."; Chapter X

Read: In the Prelude four friends listen to preludes and fugues by Bach and ask whether one should follow the single voices or the whole. It breaks off as the fugue begins; the fugue is the next dialogue. (Fermat's last theorem, about which they joke, was proved only in the 1990s.) In the chapter look for what each level of a computer leaves out.

### Argument

1. The same thing can be described on many levels.
2. A chess master sees a position in larger units and not in more detail.
3. A computer is at once circuits, machine language and the language of its programmer.
4. Some features of a system are stored nowhere in it.
5. A higher description is simpler, but less certain in detail.

### Idea: One system, many descriptions {#chunking}

Text: Hofstadter holds that a complex system can be described truly on several levels, each with its own units, and that understanding often consists in finding the right one. To gather many small units into a larger one he calls chunking. A running program is at the same time a switching of circuits, a series of instructions and, say, a game of chess. There is a price. A chunked description drops details and with them strict determination. From pressure and temperature one can tell what a gas will do, but not where a molecule goes, and of people we can say only what they will probably do. In return, patterns become visible that are lost among the details below.

Question: If the lowest level fixes everything that happens, what does a description on a higher level add?
A good answer covers:
- Regularities that hold however the parts are arranged in detail.
- Explanations and forecasts that can be reached with limited knowledge and effort.
- It has to be argued, and doesn't go without saying, whether it adds something about the thing or only a help for us.
Hint: Explain why a square peg doesn't fit a round hole, first with shapes, then with atoms.

Objection: Then the levels are in our knowledge. Only the lowest is real, and the others are conveniences for minds that can't follow the details.
Reply: Hofstadter could say that whoever knows only the details misses something true: that they form this pattern and would form it with other parts as well. Dennett worked out such a view in "Real Patterns" (1991).

### Idea: Features that are stored nowhere {#epiphenomena}

Text: Hofstadter uses a story about a shared computer to show that a system can have a feature which is written nowhere in it. The machine becomes slow as soon as about 35 people use it. Someone proposes, as a joke, to look for the place where the number 35 is stored and to change it. There is no such place; the number results from the working together of all the parts. Such features he calls epiphenomena. In the same way nobody finds a runner's best time anywhere in the runner. We also ask where a memory, a trait of character or a belief is located. Some of these may have a place in the brain and others none, and from their names we can't tell which.

Question: Which properties of a person would you expect to have a place in the brain, and which not? Give the reason in two cases.
A good answer covers:
- What can be lost or changed by itself, such as the word for one thing, is a candidate for a place.
- What shows itself only in how everything works together, such as patience, is not.

Misreading: In the philosophy of mind an epiphenomenon is a by-product that has no effects, like the whistle of a locomotive. Hofstadter uses the word for a result of the whole organisation, and does not mean that it has no effects. For consciousness he will claim in Chapter XX that it has.

### Terms

- **chunking**: taking many small units together as one
- **epiphenomenon**: here, a feature that comes from how everything works together and is stored in no part

### Connects with

- #brains: the levels of an ant colony and of a brain
- #strange-loops: whether a higher level can act on a lower one

### Essay questions

- Are there levels in the world, or only in our descriptions of it? Say what would count in favour of the one or the other.
- "A computer does only what it is told." On which level is this true, and on which is it misleading?

## Chapter XI: Brains and Thoughts {#brains}

Place: Dialogue "... Ant Fugue"; Chapter XI

Read: The four friends go on talking while the fugue plays, and what they say about devices of a fugue happens in their own talk. Look at the picture with the words HOLISM, REDUCTIONISM and MU, and note what is written on which level. In the chapter ask of each claim whether it is about brains as we know them or is a proposal; Hofstadter marks the difference.

### Argument

1. A single ant understands nothing, and yet a colony can act with sense.
2. Neurons are simple too, so thought must be looked for on a higher level.
3. There, patterns of activity stand for things; they are symbols.
4. Symbols are active: they wake one another.
5. How they are realised in the brain is not known.
6. If only their pattern matters, it might be realised in something else.

### Idea: Aunt Hillary {#colony}

Text: Hofstadter lets an Anteater tell of his friend Aunt Hillary, who is an ant colony. No ant can do much or knows anything, but the colony has moods and opinions, and the Anteater converses with it by reading its trails. Between the ants and the colony there are levels: teams, teams made of teams, which serve as signals, and at the top what the Anteater calls symbols. No ant knows what it helps to say. The colony stands for the brain, and the dispute in the dialogue is about explanation. The reductionist says that there is nothing but ants, which is true, but he can't explain the conversation. The holist says that the whole is more than its parts, but if he stops there he explains nothing either. What Hofstadter wants are the levels in between that lead from ants to meanings.

Question: Who talks with the Anteater: the ants, the colony, or nobody? Say what your answer depends on.
A good answer covers:
- Not the ants, since nothing any one of them does has the meaning of what is said.
- For the colony speaks that the answers fit the questions and can be explained on its own level.
- "Nobody" must explain why the same argument doesn't hold for neurons and persons.
Hint: Put "neuron" for "ant" and your own name for "Aunt Hillary".

Objection: Ned Block (1978) imagined the population of China linked by radio so that together they do what the neurons of a brain do. It seems absurd that this whole should feel pain. So the right organisation isn't enough for a mind.
Reply: Hofstadter could say that a brain seen from among its neurons would look just as absurd. That weakens the objection, since it rests on how things seem. It doesn't show that the colony feels anything.

### Idea: Active symbols {#symbols}

Text: By a symbol Hofstadter means a pattern in the brain that stands for something and acts. The signs of a formal system lie on paper and are moved by somebody. A symbol in the brain sleeps or is awake, and when it wakes it sends out signals that wake others. It is much larger than a neuron. Some symbols stand for classes, others for single things, and a new one can branch off from the symbol of a class and gather features of its own. Hofstadter says openly that he doesn't know whether each symbol has neurons of its own, or whether many are different ways in which the same neurons can be active. He supposes that the pattern of triggering is what counts. If so, thinking could be described on this level without mention of neurons, and might take place in another material.

Question: What must a pattern do in order to stand for a thing, and not merely be caused by it?
A good answer covers:
- It must be usable when the thing is absent, as in memory, planning and imagination.
- Its links with other patterns must fit the links between the things.
- It must be able to be wrong: to be active for the wrong thing in such a way that this counts as a mistake.

Objection: The word "symbol" takes for granted what was to be explained. A pattern is a sign only for someone who reads it, and in the brain there is no reader.
Reply: Hofstadter's answer is that active symbols need no reader. Their meaning lies in how they act on one another and fit the world. Whether this is enough for meaning is what Searle denied a year after the book; see Chapter XVIII.

### Terms

- **symbol**: an active pattern in the brain that stands for something
- **holism and reductionism**: explaining parts by the whole, and the whole by its parts

### Connects with

- #minds: a symbol for oneself
- #ai-retrospects: whether symbols in a program mean anything

### Essay questions

- "The whole is more than the sum of its parts." Give a sense in which this is true, one in which it is false, and one in which it only looks like an explanation.
- Could a mind be taken off its brain and run in another material? What would show that it was the same mind?

## Chapter XII: Minds and Thoughts {#minds}

Place: "English French German Suite", in place of a dialogue; Chapter XII

Read: In place of a conversation there is one nonsense poem, Carroll's "Jabberwocky", in English and in a French and a German version. Read all three aloud, even if you lack the languages, and note which invented words have a counterpart.

### Argument

1. Two brains are never alike neuron by neuron.
2. Nor do two people have the same symbols with the same links between them.
3. The central ones correspond, and this is enough for understanding.
4. Translation works in this way too: it carries over the role of a word and not the word.
5. A brain has subsystems, and one of them stands for the whole.
6. With this self-symbol, Hofstadter holds, consciousness comes in.

### Idea: Mapping one mind onto another {#mapping}

Text: Hofstadter asks whether one mind can be mapped onto another, and answers: never exactly, but often well enough. Neurons don't correspond one to one, and the network of symbols has grown differently in each of us. He compares two minds with two maps of the same country that people have filled in from their own imagination. The great cities and the main roads agree, the villages don't. People understand each other as long as they keep to the main roads, and they can describe a village by way of the nearest towns. "Jabberwocky" makes the case difficult. Its words have no dictionary meaning; they wake half-known words, and in each language these are others. A good translator looks for something that does in French what the original does in English.

Question: What has to agree for two people to have the same thought?
A good answer covers:
- Its place in the network: what leads to it, what follows from it, what it would be given up for.
- Since no two networks agree entirely, either sameness of thought has degrees or certain links must be singled out as decisive.

Objection: Quine argued in Word and Object (1960) that different systems of translation can fit everything people say and do, and still disagree with each other. Then there is no fact as to whether your symbol corresponds to mine.
Reply: Hofstadter could do without a single fact and speak of better and worse. A mapping is better the more of the network it preserves, and for the main roads there is seldom a serious rival.

### Idea: A symbol for oneself {#self-symbol}

Text: Hofstadter proposes that a brain with symbols for so many things also has one for itself, and that being conscious consists in this part of the brain keeping watch on what the other symbols do. The self-symbol isn't a small observer in the head. It is a very large cluster of symbols, a subsystem, which is in touch with nearly all the others. Nobody else is needed to look at the symbols; if somebody were, he would need a reader within himself, and so on without end. In the same chapter he first meets J. R. Lucas, who holds that a conscious being knows that it knows, without having a separate part for this, and so is no machine. Hofstadter shares the interest in self-knowledge and not the conclusion.

Question: Does a system that contains a model of itself know itself? What might still be missing?
A good answer covers:
- The model must be used by the system and not only by those who study it: it has to change what the system does.
- It is always partial. A complete model would have to contain a model of the model.
- Whether there is something it is like to be this system has not been answered by describing the model.

Objection: Thomas Nagel wrote in 1974 that a being is conscious if there is something it is like to be that being, and that no account in terms of function captures this. A self-symbol could then be present and nobody at home.
Reply: Hofstadter could ask what would be left over once even the system's conviction that something is left over has been explained. Nagel would answer: the experience. He and Hofstadter disagree about what there is to explain.

### Terms

- **self-symbol**: the subsystem that stands for the system itself

### Connects with

- #brains: what a symbol is
- #jumping-out: Lucas's main argument
- #strange-loops: the self-symbol and free will

### Essay questions

- Does the German "Jabberwocky" say the same as the English one? Use the case to say what a meaning is.
- Is the self a thing in the world, a symbol for something, or a symbol for nothing?

## Chapter XIII: BlooP and FlooP and GlooP {#bloop}

Place: Dialogue "Aria with Diverse Variations"; Chapter XIII

Read: The dialogue follows Bach's Goldberg Variations, which according to an old story were played to a count who couldn't sleep. Achilles can't sleep either, and they talk about a conjecture of Goldbach's and its variations. Sort the questions by whether a search for the answer must come to an end. In the chapter skim the texts of the programs.

### Argument

1. Some searches have a limit that is known before they begin.
2. The language BlooP allows only these; it computes the primitive recursive functions.
3. A diagonal argument yields a function that can be calculated, but not in BlooP.
4. FlooP allows searches without a limit, and some of its programs never stop.
5. No FlooP program can tell of all of them whether they stop.
6. No stronger language is known, and Hofstadter calls GlooP, which would be one, a myth.
7. That there is none is the Church-Turing thesis.

### Idea: Searches with and without a limit {#bounded}

Text: Hofstadter sorts calculations by whether one can state beforehand how long they may take. Is 94 the sum of two primes? Only numbers below 94 come into question, so one can try them all. Is it the difference of two primes? A pair is soon found, but no limit was known in advance, and if there were no pair the search would never end. In his toy language BlooP each loop must state its maximum number of rounds before it starts. What can be computed in this way is called primitive recursive, and every such program stops. TNT can settle each single fact of this kind, by proving it or proving its negation. FlooP also allows loops without a limit. A function is general recursive if its FlooP program stops for every input, and partial recursive if the program may run on for some.

Question: "Every even number greater than 2 is the sum of two primes." How does testing one number differ from settling the claim?
A good answer covers:
- For a single number the search has a limit and always gives an answer.
- For the claim one would search for an exception, and this search ends only if there is one.
- So a search could refute the claim, but only a proof could establish it.

Misreading: "Without a limit" is taken to mean "hopeless" or "endless". Many such searches end, and often one can prove that they do. Ackermann's function can be computed for all numbers, and still it grows faster than any function that BlooP can compute.

### Idea: The diagonal and the halting problem {#diagonal}

Text: Hofstadter shows by Cantor's diagonal method that no list produced by a rule contains exactly the functions that can be computed for every number. Let all BlooP programs with one input be listed. Now take for each n the nth program, give it n, and add 1 to the result. This can be computed, since BlooP programs always stop, but it differs from every program in the list at one point. So no BlooP program computes it. With FlooP the argument breaks down, since the nth program may never stop for n. Suppose a FlooP program could tell this in advance. Then one could repair the function by answering 0 in such cases, and FlooP would contain a program that differs from every FlooP program. So there is no such test. This is called the unsolvability of the halting problem; in substance Turing proved it for his machines in 1936.

Question: Does this show that there are programs of which nobody can ever know whether they stop?
A good answer covers:
- It shows that no single method gives the right answer for all programs.
- For many programs the answer can be proved, or is seen by running them.
- Whether some particular program is beyond every possible proof does not follow from the theorem.
Hint: Compare: there is no cure for all diseases. Is there therefore a disease that has no cure?

### Terms

- **primitive recursive**: computable with loops whose greatest number of rounds is fixed before they start
- **general recursive**: computable by a program that stops for every input
- **partial recursive**: computable by a program that may fail to stop for some inputs
- **diagonal method**: making something that differs from the nth item of a list at the nth place

### Connects with

- #figure-ground: sets that can be listed but not decided
- #church-turing: the thesis and its versions

### Essay questions

- A program runs, and nobody knows whether it will stop. Is it already settled that it will or that it won't? What do you assume in your answer?
- Does a diagonal argument show that there are more things than any list can hold, or that certain lists can't be made?

## Chapter XIV: On Formally Undecidable Propositions of TNT and Related Systems {#undecidable}

Place: Dialogue "Air on G's String"; Chapter XIV

Read: The title of the dialogue plays on Bach's Air on the G String; the matter is strange telephone calls, in which a phrase comes after its own quotation. Find out how a sentence can speak of itself without the word "this". Go slowly as far as the second theorem.

### Argument

1. Whether something is a proof in TNT can be checked by a limited calculation.
2. So TNT can express this and settles each single case.
3. A formula applied to its own number yields a string G that denies its own provability.
4. If TNT is consistent, G is not a theorem.
5. If it is ω-consistent, the negation of G isn't one either.
6. So TNT can be extended in two directions, and one of them leads to strange numbers.
7. If TNT is consistent, it can't prove the string which says so.

### Idea: How G is built {#building}

Text: Gödel's proof, as Hofstadter presents it, joins two ideas. The first is that TNT can speak of proofs in TNT. A proof is a series of strings and so has a number, and whether the number m belongs to a proof of the string with the number n can be checked by a limited calculation. TNT therefore settles each such case correctly. "n is the number of a theorem" is another matter. It says that there is some such m, and here the search has no limit; TNT can express this, but not settle every case. The second idea is self-reference without "this". One takes a string with a free variable and puts the string's own number in place of the variable. Hofstadter calls this arithmoquining, after Quine, who had made a phrase speak of itself by way of its own quotation. Applied to a string that says "what results from a in this way is not a theorem", it yields G.

Question: What would go wrong in the proof if one of the two ideas were missing?
A good answer covers:
- Without the first, TNT couldn't speak of its theorems, or couldn't be relied on in the single cases.
- Without the second, it could speak of theorems, but no string would speak of itself.
- The truth escapes through the gap between checking a given proof, which has a limit, and looking for one, which has none.

### Idea: Neither G nor its negation {#first}

Text: Gödel's first incompleteness theorem says that TNT proves neither G nor `~G`, if it is free of contradiction in a sense that has to be made exact. The two halves need different conditions. If TNT is consistent, G is not a theorem, for TNT would recognise a proof of G as one and so also prove `~G`. For the other half Gödel assumed more, ω-consistency. If `~G` were a theorem, TNT would claim that there is a proof of G and at the same time refute each single number as a candidate; plain consistency doesn't exclude this. J. B. Rosser showed in 1936 that for a slightly different sentence plain consistency is enough. The theorem holds for every consistent system whose axioms and proofs can be recognised mechanically and which contains enough arithmetic. It says "undecidable in this system" and never "undecidable in itself".

Question: G can't be proved in TNT, and still we call it true. What are we relying on?
A good answer covers:
- The proof about TNT gives a conditional: if TNT is consistent, then G.
- To drop the "if" we need a reason to think TNT consistent, for instance that its axioms are true of the numbers.
- The reasoning takes place outside TNT, and "true" means here: true of the ordinary whole numbers.

Objection: Wittgenstein asked, in remarks published in 1956, in what system G is supposed to be true, if not in the one in which it isn't proved. At first this was put down to misunderstanding. Some later readers, such as Floyd and Putnam (2000), find a serious point in it.
Reply: Hofstadter has kept "true" and "provable" apart since Chapter II: a string is true by what it says about numbers. Whoever sides with Wittgenstein must say how truth in arithmetic could consist in proof, when no system proves enough.

### Idea: The second theorem and its limits {#second}

Text: Gödel's second theorem says that TNT, if it is consistent, can't prove its own consistency. The statement can be written in TNT, for instance by saying that `0=S0` is not a theorem. The first theorem's argument can also be carried out in TNT, so that TNT proves: if TNT is consistent, then G. If it proved its consistency as well, it would prove G, and it doesn't. Three things are easily overlooked. Other systems can prove TNT consistent, so the theorem doesn't make consistency unprovable or doubtful. A system's word for its own consistency would be worth little, since an inconsistent system proves that too. And the theorem concerns the natural way of expressing "provable". With contrived expressions, such as one that goes back to Rosser, a system can prove a string that, seen from outside, also says that it is consistent.

Question: What did Hilbert's programme lose through this theorem, and what did it not lose?
A good answer covers:
- It lost the plan to secure arithmetic by simple finite reasoning of a kind that TNT itself contains.
- It did not lose the possibility of other consistency proofs, which use something that TNT lacks.

Misreading: The theorem is said to show that nobody can know whether mathematics is consistent. It speaks of a proof within the same system. Whoever has good reason to hold the axioms true has just as good reason to hold the system consistent.

### Idea: Supernatural numbers {#supernatural}

Text: Since TNT, if consistent, doesn't prove G, one can add `~G` to it without contradiction. Hofstadter asks what such a system would be speaking of. `~G` says that there is a number which codes a proof of G. TNT proves of 0, of 1, of 2 and so on that it is not this number. So if the system speaks of anything, it must be of further numbers that come after all the ordinary ones. Hofstadter calls them supernatural; logicians say non-standard. They obey every theorem of TNT, and none of them can be reached from 0 by adding 1 finitely often. The proof of G which such a number "codes" would be infinitely long, and so it isn't a proof. The extended system is consistent and ω-inconsistent. Hofstadter compares the two ways of extending TNT with the two kinds of geometry. One should add where the comparison ends: we mean the ordinary numbers by 0, 1, 2 and so on, G is true of them, and we already use them when we say that a proof is finite.

Question: "`~G` is false, so a system that contains it is worthless." Defend this or reject it.
A good answer covers:
- `~G` is false if it is read as speaking of the ordinary numbers.
- Over a larger domain it is true, and since the system is consistent there are such domains.
- Whether it is worth anything is a further question. Numbers of a related kind made it possible to calculate exactly with infinitely small quantities.

Objection: Hilary Putnam argued in "Models and Reality" (1980) that nothing in our theories shuts out unintended readings. Then our own talk of "the numbers" doesn't single out the ordinary ones either.
Reply: Hofstadter could point to what we do besides stating theories: we count, and we write strings and proofs of finite length. Whether this use fixes what we mean, or only adds more theory, is disputed to this day.

### Terms

- **proof-pair**: two numbers of which the first codes a proof of the string coded by the second
- **arithmoquining**: putting the number of a formula into the formula itself
- **ω-consistent**: never claiming that something exists while refuting each single case; this is more than consistency

### Connects with

- #mumon: the same proof in outline
- #jumping-out: what happens if one adds G instead

### Essay questions

- What do we mean when we call G true? Compare an answer by way of the numbers themselves with an answer by way of what we would accept as a proof.
- If no theory can fix its own subject matter, what does fix what we speak of?
- Is mathematics like geometry after its division, a field of equally good alternatives? Say where you would draw a line.

## Chapter XV: Jumping out of the System {#jumping-out}

Place: Dialogue "Birthday Cantatatata ..."; Chapter XV

Read: Achilles tries to convince the Tortoise that it is his birthday, and every answer is met with another doubt. He then offers a rule that covers infinitely many answers at once. Compare this with Carroll's dialogue in Chapter II. In the chapter keep two things apart: what is proved about systems, and what is concluded from it about minds.

### Argument

1. If one adds G to TNT, the new system has a Gödel sentence of its own.
2. If one adds all such sentences by a rule, there is again another.
3. So incompleteness belongs to every consistent formal system of sufficient strength.
4. Lucas infers that minds, which see these truths, are not machines.
5. But nobody can always carry the series further.
6. A system may look at itself, but it can't leave itself.

### Idea: A gap that can't be filled {#essential}

Text: Hofstadter shows that TNT can't be completed by adding what is missing. If G becomes an axiom, there are new proofs, and so a new sentence that says it isn't provable in the new system. One can add that too, and the next, and even infinitely many at once by a rule. But as long as the rule is mechanical the result is a formal system again and has its own Gödel sentence. He calls this essential incompleteness and names three conditions under which every consistent system has it. The system can express the statements about numbers. It settles every case of each relation that a program which always stops can decide. And its axioms and proofs can be recognised by a test that ends. Whoever wants to escape must give up one of them. The set of all truths of arithmetic is complete, but no test tells what belongs to it.

Question: Take all true statements of arithmetic as axioms. Which condition is violated, and what has been lost?
A good answer covers:
- The third: no test decides whether a statement is one of the axioms.
- Nobody could check a proof, since any step might claim to be an axiom.

Objection: Michael Dummett (1963) drew another lesson. It isn't that truth lies beyond all proof, but that our concept of number can't be laid down once and for all, because each exact account of what we accept gives us a means of going beyond it.
Reply: Hofstadter could accept this as a description of the series of additions. They differ over whether a truth which nobody can yet prove was already there to be found.

### Idea: Lucas against the machines {#lucas}

Text: J. R. Lucas argued in 1961 that Gödel's theorem shows minds not to be machines. A machine that does arithmetic corresponds to a formal system. If it is consistent, there is a sentence it can't prove, while we, from outside, see that the sentence is true; and so for every machine. Hofstadter rejects this. His main reply concerns "for every machine". To find the new sentence each time one must be able to name ever more complicated systems, and it is proved that no mechanical rule names them all. Somewhere each human being loses the thread as well, so we have no unlimited power that machines lack. He also takes over a sentence of C. H. Whiteley's (1962), which says of itself that Lucas can't consistently assert it. It seems to be true, the rest of us can say so, and nobody concludes that we are more than Lucas.

Question: At what point does Lucas's argument need more than Gödel's theorem gives?
A good answer covers:
- The theorem gives: if the system is consistent, its sentence is true. The system itself can prove this conditional.
- To assert the sentence without the "if", one must know that the system is consistent.
- For a system rich enough to equal a human mind it is doubtful that anyone could know this, and human beings are not obviously consistent.

Misreading: Gödel is said to have proved that the mind is no machine. He drew a more careful conclusion in 1951: either the mind surpasses every finite machine, or there are problems about numbers it can never solve. He favoured the first, but not as a consequence of the theorem alone.

Objection: Roger Penrose renewed the argument in 1989 and 1994: if our mathematical insight followed a procedure which we could know to be sound, we could go beyond it. So it follows no such procedure.
Reply: The answer most often given goes back to Putnam (1960) and Benacerraf (1967): only the conditional is known to us, and we may be machines without being able to find out which. Hofstadter adds in Chapter XVII that a brain may run by strict rules below and still reason informally and make mistakes above.

### Terms

- **essential incompleteness**: incompleteness that remains whatever is added, as long as the result is still a formal system
- **ordinals**: numbers that go on counting beyond the finite; here they number the successive systems

### Connects with

- #church-turing: a further answer to Lucas
- #strange-loops: whether a self can look at itself without leaving itself

### Essay questions

- Put Lucas's argument in its strongest form and say what would have to be known about human beings for it to succeed.
- Hofstadter calls it a myth that anyone can step out of himself completely. What does someone do who goes beyond himself by reflection, and is there a last step to it?

## Chapter XVI: Self-Ref and Self-Rep {#self-rep}

Place: Dialogue "Edifying Thoughts of a Tobacco Smoker"; Chapter XVI

Read: In the dialogue look for things that contain or produce their own likeness, such as a television camera pointed at its own screen, and for pictures by Magritte. In the chapter work through the sentences and the self-printing program. The rules of Typogenetics can be skimmed; it is a game that imitates the cell.

### Argument

1. Sentences refer to themselves openly or in a hidden way.
2. A program can print its own text without having a copy to look at.
3. It uses one piece of text twice, as instruction and as material.
4. In the cell DNA is likewise used twice: it is translated and it is copied.
5. So logic and biology can be laid side by side, code against code.
6. Some sentences say of themselves that they can be proved.

### Idea: Used once, mentioned once {#quining}

Text: Hofstadter asks how something can contain a complete description of itself, when the description seems to need another one that describes it too. The solution is named after Quine. A text has two parts, one of them instructions and the other the same text as mere material. The instructions say: set the material down once as it stands and once as a quotation. The same words are used once and mentioned once, and no regress begins. On this plan Hofstadter writes a program that prints its own text. He also shows how much lies with the reader. A sentence that begins with "this sentence" needs somebody who knows the language, knows what a sentence is, and finds out what "this" points to.

Question: Compare the two ways of self-reference, "this sentence" and the program that prints itself. What is done by the text, and what by the reader or the machine?
A good answer covers:
- "This" only points, and everything depends on someone who understands pointing.
- The program describes itself in full, but needs a machine that carries out the instructions.

Objection: John Perry showed in 1979 that "I" can't be replaced by a description. I may know everything about a certain person and not know that I am this person. Quine's method gives a text that describes what is in fact itself, and not one that takes itself to be so.
Reply: Hofstadter could grant this for sentences and short programs. For an "I" he asks for more, a symbol for oneself that guides what one does. Whether that supplies what is missing is the question of Chapter XX.

### Idea: What reproduces itself {#copying}

Text: Hofstadter asks when a thing reproduces itself and is not merely reproduced. A page laid on a copying machine is copied, but does not copy itself. What matters is how much of the work is directed by the thing itself. The cell is his chief example. Its DNA is copied as a mere chain, and it is also translated, through the genetic code, into proteins, which do the work of the cell, including the copying. Hofstadter sets this beside Gödel's proof. In both there is a chain of signs that is only a chain on one level and, through a code, bears on itself on another; the genetic code corresponds to Gödel numbering. The record players return too, for a virus is like a record that ruins the player which plays it.

Question: Where does the comparison between DNA and Gödel's G hold, and where does it break down?
A good answer covers:
- It holds in that one chain has two roles, connected by a code that something has to apply.
- It breaks down in that G says something true or false, while DNA brings something about.
- So "about itself" means reference in one case and causal influence in the other, and one has to ask whether these are the same.
Hint: Could a strand of DNA be wrong, in the sense in which a sentence is?

### Idea: Sentences that call themselves provable {#henkin}

Text: Beside Gödel's sentence Hofstadter puts its counterpart, a sentence that says of itself that it is a theorem. Leon Henkin asked in 1952 whether it is one. If it is, it is true; if it isn't, it is false; either seems possible. Martin Löb gave the answer in 1955: with the usual way of expressing "provable", every such sentence is a theorem, and so it is true. His result goes further. Take any sentence whatever: if a system like TNT proves that this sentence is true in case it is provable, the system already proves the sentence. So a consistent system can't confirm in general that what it proves is true. It can do this only for what it has proved. If one takes a false sentence such as `0=S0`, Gödel's second theorem follows. Hofstadter also considers sentences that not only claim to have a proof but describe it; these may be false.

Question: Why can't a system of this kind confirm that everything it proves is true?
A good answer covers:
- By Löb's theorem the confirmation for a single sentence would already bring a proof of it, also for false ones.
- For an absurd sentence the confirmation amounts to the system's consistency, which it can't prove.

Misreading: Löb's theorem is taken to mean that a sentence becomes provable merely by claiming to be. But it rests on rules which the usual expression for "provable" obeys. Georg Kreisel showed in 1953 that with artificial expressions, which pick out the same theorems, a sentence that calls itself provable can even be refuted. And "This sentence is true" also asserts something of itself, yet nothing decides whether it is true.

### Terms

- **quine**: the word now used for a program that prints its own text, after the philosopher Quine

### Connects with

- #undecidable: Quine's method in arithmetic
- #consistency: the record players
- #strange-loops: from self-reference to a self

### Essay questions

- Is there a transition from things that act on themselves, as DNA does, to things that refer to themselves, as we do? Say what would have to be added.
- Can a person have good reasons to think himself reliable? Compare your answer with what Löb proved about systems.

## Chapter XVII: Church, Turing, Tarski, and Others {#church-turing}

Place: Dialogue "The Magnificrab, Indeed"; Chapter XVII

Read: The title of the dialogue plays on Bach's Magnificat. The Crab plays strings of TNT on his flute, and Achilles compares those he finds beautiful with those that are true. In the chapter write the versions of the Church-Turing thesis below one another, and note at each step what is claimed in addition.

### Argument

1. Whatever can be calculated by a definite method, a program can calculate: the Church-Turing thesis.
2. It has modest and bold versions, up to one about all thinking.
3. The boldest rests on the belief that what brains do can be simulated.
4. Church: no method decides what is a theorem of TNT.
5. Tarski: TNT can't even express what is true in it.
6. So no method can do what the Crab seems to do.
7. Meaning is a kind of form too, but no limited test will find it.

### Idea: One thesis, many versions {#thesis}

Text: The Church-Turing thesis says that whatever can be calculated by a definite method can be calculated by a program, for instance in FlooP. It can't be proved, because "definite method" is not an exact notion; in its favour is that all attempts to make the notion exact have come out equal. Hofstadter sets several versions side by side. A modest one speaks only of methods that can be handed on in words, so that others get the same results. A bolder one adds that the mind, looked at in the right way, takes the same steps as the program. The boldest, which he calls the AI version, says that a program could imitate whatever goes on in a mind. Whoever accepts the first version hasn't yet accepted the last, and Hofstadter himself speaks of faith at this point, beside the arguments.

Question: What must one believe in addition in order to go from "every method of calculation can be programmed" to "all thinking can be programmed"?
A good answer covers:
- That thinking follows definite methods on some level, or that the processes in the brain can be calculated closely enough.
- That a simulation of thinking is thinking, whereas a simulated storm makes nobody wet.

### Idea: What can't be listed or expressed {#tarski}

Text: Three limits of TNT, Hofstadter's version of arithmetic, have to be kept apart. Its theorems can be listed, but no method decides for every string whether it is one; this is Church's theorem of 1936. The truths about numbers can't even be listed, for a system that yielded exactly these would be complete. And Tarski showed that TNT has no formula that applies to exactly the numbers of its true strings. If it had one, a string could be built, in the same way as G, that says of itself that it is not true, and the liar paradox would stand in the middle of arithmetic. "Provable in TNT" can be expressed in TNT, "true" can't. In a richer language truth in TNT can be defined without any trouble.

Question: Why is a string that says "I am not provable" harmless, while one that says "I am not true" can't exist in TNT?
A good answer covers:
- Between being true and being provable there is room: the first string is true and unprovable.
- The second would be true exactly if it weren't; there is no room left.
- Such a string is impossible; but if TNT had an expression for "true in TNT", it could be built. So there is no such expression.

Misreading: Tarski is said to have shown that truth can't be defined. He showed that a language of this kind can't contain a truth predicate for itself, and how to define truth for it in a stronger language. Whether our everyday language, which has the word "true", falls under this is disputed.

### Terms

- **Church-Turing thesis**: the claim that the exact notion of a program covers everything that can be calculated
- **syntactic and semantic form**: form found by limited tests, and form that shows itself only to open-ended ones

### Connects with

- #location-of-meaning: whether meaning belongs to the text
- #jumping-out: the argument with Lucas goes on here

### Essay questions

- Hofstadter ends the chapter with the proposal that meaning is a form too, but one that no limited test can find. Does this make it a property of the text, or a relation between a text and a mind?
- Is a simulated thought a thought? Say what distinguishes the case from a simulated storm, if anything does.
- If a language can't speak of its own truth without a contradiction, how do we manage to speak of the truth of what we say?

## Chapter XVIII: Artificial Intelligence: Retrospects {#ai-retrospects}

Place: Dialogue "SHRDLU, Toy of Man's Designing"; Chapter XVIII

Read: The dialogue goes back to a real record of Terry Winograd's program SHRDLU, which converses about a small world of blocks; the title plays on "Jesu, Joy of Man's Desiring". Test the program in your mind: what would you ask it to see whether it understands?

### Argument

1. Turing replaced "Can machines think?" with a game of questions and answers.
2. He replied to the usual objections, among them one that rests on Gödel.
3. What a machine can do is soon no longer counted as thinking.
4. Programs play games, prove theorems and talk, each in a small world.
5. The hard part is knowledge: to represent it and to have the right piece at hand.
6. SHRDLU joins grammar, meaning and reasoning, but knows only blocks.

### Idea: Turing's test {#turing-test}

Text: Alan Turing proposed in 1950 to replace the question whether machines can think by a test. An interrogator exchanges written messages with a human being and a machine and has to find out which is which. Hofstadter defends the approach. We judge other people too by what they say and do, and whoever won't accept this for a machine should explain why he accepts it for people. He goes through the objections which Turing had discussed, for instance that a machine can do only what we order it to do. He also passes on a remark credited to Larry Tesler: what machines have learned to do is no longer counted as intelligence. One may see prejudice in that, or the discovery that a task can be done without what we meant by the word.

Question: What would a machine show by passing such a test: that it thinks, that it is reasonable to suppose so, or neither?
A good answer covers:
- The test is about evidence. Behaviour can be the best evidence for thinking without being the same as thinking.
- Passing shows more the more freely the questions may range and the longer they go on.
- For other people we also rely on their being made as we are, and it has to be said how much this matters.

Objection: John Searle (1980) imagines himself in a room, where he answers Chinese questions by following rules written in English. From outside all is well, and yet he doesn't understand a word of Chinese. So running a program is not enough for understanding.
Reply: Hofstadter and Dennett answered in The Mind's I (1981). It is the whole system that would understand, not the man in it, and the story hides how vast such rules would have to be. Searle had met the first point already in his paper: he could learn the rules by heart, and would still not understand.

### Idea: A small world understood {#shrdlu}

Text: SHRDLU, which Terry Winograd wrote around 1970, converses in English about coloured blocks and moves them in a simulated space. What impresses Hofstadter is how it is built. Grammar, meaning and reasoning are not separate stations, one after the other. They consult one another while a sentence is being worked out, and a word is linked to something the program does. At the same time he sees how narrow it is. "Block" leads to moves in this one space, and not to weight, toys or broken windows. To him the main problem is knowledge: how to represent so much of it, most of it vague, so that the part that matters is there at the right moment.

Question: SHRDLU picks up the red block when it is told to. Does it understand "red block"?
A good answer covers:
- In favour: it uses the words rightly in its world, also in sentences it has never met.
- Against: it has never seen anything red, and the links from the block to everything else are missing.
- One has to decide whether understanding comes in degrees, or whether something has to be present which no extension would add.

Objection: Hubert Dreyfus argued in What Computers Can't Do (1972, enlarged in 1979) that such small worlds can't be put together into a large one. Understanding rests on bodily skills and a background which do not consist of facts and rules.
Reply: Hofstadter too holds that a heap of facts and rules on one level won't do. He concludes that concepts must be built differently, as networks with many levels that can shift, and not that no program could have them.

### Terms

- **Tesler's theorem**: his name for the remark that intelligence is always what machines can't do yet

### Connects with

- #brains: active symbols, the opposite of signs moved by rules from outside
- #ai-prospects: what Hofstadter thinks is missing

### Essay questions

- Must a being have a body, and needs of its own, in order to mean anything by its words?
- Would you need to know how a speaker works inside to decide whether he understands you? Take a person, SHRDLU and a present-day language model.

## Chapter XIX: Artificial Intelligence: Prospects {#ai-prospects}

Place: Dialogue "Contrafactus"; Chapter XIX

Read: In the dialogue the friends watch football on a television set that also shows what would have happened if something had been different. In the chapter solve some of Bongard's picture puzzles before you read the discussion, and watch how you change your description of a picture. At the end Hofstadter ventures ten guesses about the future; write down your own before you read them.

### Argument

1. Minds constantly consider what would be if something were a little different.
2. Not everything gives way equally easily.
3. To see sameness one needs descriptions on several levels that can be revised.
4. Analogy lays one conceptual skeleton on another.
5. Intelligence will come from such abilities and not from speed.

### Idea: What almost happened {#almost}

Text: For Hofstadter it is we who settle what nearly happened; the facts by themselves contain no such nearness. After an accident we think: if only he had left a minute later. We hardly think: if only there were no friction. Neither of the two happened, and in his view the world itself does not mark the first as nearer. It is our description of a situation that has parts which give way easily and others which hold. He speaks of layers of stability, from what we treat as constant to what we vary without thinking. Such sliding goes on in us all the time, and he puts it close to the centre of intelligence.

Question: Is "almost" a fact about the world? Compare two cars that miss each other by a hand's breadth with a lottery ticket that is wrong by one digit.
A good answer covers:
- With the cars a small difference in the causes would have led to a crash, so there is nearness in the events themselves.
- The ticket was in no such way nearer to winning than any other; its nearness lies in how we write numbers.
- So one needs a reason why one measure of "small difference" is better than another.

Objection: David Lewis (Counterfactuals, 1973) explains "if it had been so" by possible worlds that are more or less like ours. Such statements are then true or false, and not only a matter of how we think.
Reply: Hofstadter could ask what decides which world is more like ours. The order that Lewis needs looks like the layers of stability over again. The dispute is then whether we find this order or make it.

### Idea: Skeletons of concepts {#skeletons}

Text: Hofstadter looks for the core of intelligence in the ability to find a common skeleton in different things. In Bongard's puzzles there are six pictures on the left and six on the right, and one has to find what separates them. One begins with a description, compares, and throws it away if it leads nowhere. No fixed list of features is enough, because the next puzzle may need one that nobody thought of. Analogies work in the same way. Two things are laid on each other at a level where they have a skeleton in common, like a crab canon and a pair of strands that run in opposite directions. He proposes concepts in a network, where neighbours can slip into one another. How a mind finds the right level among endlessly many remains open, as he admits. Later, with Melanie Mitchell, he built Copycat, a program that looks for such analogies between strings of letters.

Question: Someone says that nations have a childhood. What carries over from persons to nations, what slips, and what decides whether the comparison is any good?
A good answer covers:
- A skeleton is named, such as growth, dependence and early events that leave marks.
- It is said what doesn't carry over, for instance parents, or an age at which childhood ends.

### Idea: Forecasts and what became of them {#forecasts}

Text: At the end of the chapter Hofstadter makes guesses about artificial intelligence, and some can now be checked. He expected that a program able to beat everyone at chess would need general intelligence and would not be merely a chess player. He thought that great music would require a program that had lived in the world, that feelings would come from the organisation of the whole and not be built in, and that a thinking machine might be slow at sums. What follows is later than the book. In 1997 Deep Blue beat the world champion by vast search; the year before, Hofstadter had already said that chess needs less thinking than he had believed. In 2018 he still argued that translation programs work without understanding. In 2023 he said in an interview that the new language models were shaking some of his deepest beliefs, and that this frightened him.

Question: A forecast about machines fails. When does this show that the machine is cleverer than expected, and when that the task needs less intelligence than was thought?
A good answer covers:
- One has to look at how the task is done: by search through millions of positions, or by something like concepts.
- It matters whether the ability carries over to other tasks.
- To avoid explaining every success away, one should say beforehand what would count.

Objection: Today's language models were not given the active symbols or the self-symbol that Hofstadter asked for. If they converse well, such a structure isn't necessary, or else their conversation is not what it seems.
Reply: In 2023 he said himself that he was surprised how much came out of networks in which activity runs only forwards. Someone defending the book could reply that the structure may have formed in training, and that this has to be looked for and not assumed.

### Terms

- **slippage**: the giving way of one part of a description to a neighbouring one
- **conceptual skeleton**: what remains of a thing when one describes it abstractly enough to compare it with another

### Connects with

- #intro: how rules can be flexible
- #recursion: sameness in distorted copies

### Essay questions

- Could there be a world with facts but with nothing that might have been otherwise?
- What would a machine have to do for you to say that it has a concept and not only a word? Test your answer on present-day programs and on yourself.

## Chapter XX: Strange Loops, Or Tangled Hierarchies {#strange-loops}

Place: Dialogue "Sloth Canon"; Chapter XX; closing dialogue "Six-Part Ricercar"

Read: In the "Sloth Canon" one speaker follows another at half the speed and turned upside down, as in a canon from the Musical Offering. The chapter gathers the whole book; read it slowly. In the "Six-Part Ricercar" Babbage, Turing and the author himself join the company. Ask who is writing whom, and then read the beginning of the Introduction again.

### Argument

1. In a tangled hierarchy a higher level acts back on a lower one.
2. Beneath every such tangle there is a level that stays untouched.
3. For the mind this is the neurons; no thought changes their laws.
4. Still, what happens may be explicable only on the level of thoughts.
5. G is the model: only its higher meaning shows why it can't be proved.
6. A self arises when a system's symbol for itself has effects in the system.
7. So Hofstadter takes the "I" to be a strange loop in a brain.

### Idea: The level underneath {#inviolate}

Text: Hofstadter claims that beneath every tangled hierarchy there lies a level that is not tangled and makes the tangle possible. In Escher's picture each hand draws the other, but both were drawn by Escher, who is not in the picture. Three writers could each exist only as a figure in a novel by the next, in a ring, provided that a fourth has invented all three. A game may allow its players to change the rules, and the rules for changing rules, and still rest on customs that no move can touch. So it is with us. The symbols in a brain act on one another and on the symbol for the whole. The neurons that carry them follow laws which no thought alters.

Question: Is there such an untouched level beneath a language, or beneath a state whose courts judge the limits of their own power? Take one case.
A good answer covers:
- It describes the tangle: what judges or changes what, and where this comes back to the start.
- It looks for what carries it without being part of it, such as habits of obedience or a shared form of life.
- It asks whether this level is really untouched, or only changes more slowly.

Objection: With pictures and novels a maker stands outside. The world as a whole has no outside. Why should it not contain a loop that rests on nothing?
Reply: Hofstadter gives examples and no proof. He could call it a rule for explaining: whenever we came to understand how a loop is possible, it was by finding what carries it. That a loop without support would be inexplicable doesn't show that there is none.

### Idea: Explanation from above {#downward}

Text: Hofstadter argues that the reason for something may lie on a high level and be invisible on a lower one, though nothing happens against the laws of the lower. G is his model. Why is it no theorem of TNT? Among the strings one sees only that derivation after derivation fails to produce it. The reason appears when G is read, through the code, as a statement about itself. In the same way, he supposes, a complete description of the neurons would lack no fact, but it would lack the concepts in which consciousness can be explained. He therefore speaks of the top level reaching down to the bottom while being determined by it. No extra force is meant. The claim is that some explanations of what a brain does can be given only in terms of symbols, beliefs and a self.

Question: In what sense does my thought move my hand, if the neurons are enough to move it?
A good answer covers:
- The two explanations need not compete if one describes a pattern and the other what it is made of.
- The higher one says what would have happened otherwise: the same movement with other neurons, if the thought had been the same.
- It has to be said whether "the higher level acts on the lower" means more than this.

Objection: Jaegwon Kim argued against views of this kind from the late 1980s on: if an event has a sufficient physical cause, a mental cause is either the same thing or superfluous. And the reason for a theorem is not a cause of anything, so G is the wrong model.
Reply: Hofstadter could grant that G shows something about explanation only. He would then ask why the word "cause" should be kept for the lowest level, if the pattern explains what nothing else does.

### Idea: Gödel outside of logic {#metaphor}

Text: Hofstadter warns against carrying Gödel's theorem into other fields as if it had been proved there. It is a theorem about formal systems. For psychology, politics or art it can supply comparisons, and these may be good or bad. One that he offers concerns sanity. To judge whether I am sane I have only my own judgement, the very thing in question, much as a system can't vouch for its own consistency. But that no mind can understand itself does not follow from Gödel. There may be truths about ourselves that we shall never see. That our minds are too complicated for us in their general plan has not been shown, and Hofstadter expects that they can be understood on a high level, if one gives up the details. What the theorem can do is show that the thought of such a limit makes sense.

Question: "According to Gödel nobody can fully understand himself." What would have to be true of people for this to follow?
A good answer covers:
- A person would have to be, or be equivalent to, a consistent formal system with mechanical rules.
- "To understand oneself" would have to mean proving every truth of a certain kind about oneself.
- Even then it would follow only that some such truth is left out, and it might be one that interests nobody.

Misreading: "Gödel showed that everything is relative." The theorem is itself strictly proved. It separates what a system proves from what is true of the numbers, and it says nothing about morals, physics or opinions.

### Idea: Free will and the self-symbol {#free-will}

Text: Hofstadter thinks that the question of free will is badly put if it asks whether the will can break the laws of nature. He compares a marble rolling down a hill, a calculator working out a number, a program that plays chess, a robot at a fork in a maze, and a human being who has to decide. Whether chance enters somewhere makes no difference; nobody is free because a die is thrown in him. We speak of choosing when a process is described on a level where there are alternatives which the one who chooses has in view. In a human being the self-symbol takes part in this. It watches some of what goes on and influences it, but much remains hidden from it. From this mixture of knowing oneself and not knowing oneself comes, in his view, the feeling of free will.

Question: Does this explain freedom, or only the feeling of being free? What would you ask for in addition?
A good answer covers:
- It explains the feeling by the fact that the self sees its decisions and not all that leads to them.
- It explains more if the self-symbol is truly among the causes, so that what I think of myself changes what I do.
- Whoever asks for more, such as having been able to act otherwise in exactly the same state, must say how chance would help.

Objection: Spinoza said that people think themselves free because they know their actions and not the causes of them. If the feeling rests on ignorance, it is an illusion, and Hofstadter has explained it away.
Reply: He could answer that not knowing is only one half. The other half is that the self really takes part. Whoever calls this too little has to describe a freedom that isn't chance and isn't this.

### Idea: "I" as a strange loop {#self}

Text: Hofstadter's answer to the question of the book is that a self is a strange loop. It arises where the symbols of a system describe this system, and where the description has effects in the system, so that what describes and what is described can't be kept apart. He illustrates it with Escher's Print Gallery. A man looks at a picture of a town, and in the town is the gallery in which he stands. In the middle Escher left a blank spot. Hofstadter holds that he couldn't have filled it by the rules of the picture, and sees in this a parable of incompleteness: a system can't represent itself within itself without a remainder. The "I" is then no thing in the brain, and not nothing either. It is a pattern that keeps itself going by referring to itself. In I Am a Strange Loop (2007) he made this his main thesis, because too many readers had missed it here.

Question: The drawn hands, Gödel's G and a person all have a loop. What does a loop need in addition in order to be somebody?
A good answer covers:
- Its symbols must act: the description has to change what is described. G lies on paper and changes nothing.
- It must deal with a world, remember, and have something at stake, or it must be shown why this isn't needed.
- It must be asked whether these additions make up a subject, or only a system that behaves like one.

Objection: The loop in G is a relation between numbers under a code that we have laid down. That I am I needs no code and no reader. Hofstadter has found a pattern that selves may also have, and not what makes them selves.
Reply: He could say that a code nobody laid down is just what a brain has: its symbols fit the world because of how they grew and act. If that is right, the loop is there for itself and not for a reader. Whether it is then also felt is the question on which he and Nagel part.

Objection: The blank spot isn't necessary. Long after the book, in 2003, Hendrik Lenstra and Bart de Smit published how the rule of the picture would fill it: with the whole picture again, turned and smaller, and so on without end.
Reply: Hofstadter could say that no finite drawing can do this to the end. But the comparison with Gödel has become weaker, since the gap then comes from the finite paper and not from self-representation as such.

### Terms

- **inviolate level**: the level beneath a tangle which the tangle can't reach
- **downward causality**: his way of saying that the higher level helps to settle what happens on the lower

### Connects with

- #intro: the first account of strange loops
- #minds: the self-symbol
- #jumping-out: looking at oneself without leaving oneself

### Essay questions

- Is "the self is a strange loop" an explanation, a definition or a metaphor? Say what would count against it.
- If the self is a pattern, could there be two of one self, or half of one? What follows for death?
- The book is meant to be an instance of what it describes: its end leads back to its beginning. Has a work that refers to itself shown anything about selves?
