---
common-lessons: 1
id: mechanics-mit-801sc
work: Classical Mechanics (8.01SC, Fall 2016)
author: MIT OpenCourseWare
link: https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/
lessons-by: Common, written with an AI
---

# Mechanics, along MIT 8.01SC

The first physics course at MIT, as its teachers have put it on the web for everyone. It follows their twelve weeks. How long a week takes you is your own business; two or three real weeks for each is a good pace beside other things.

Each lesson has the short videos of that lesson, the pages of the course's own book that go with it, and a few questions to see whether it has settled. Every week ends with practice: problems worked out on video, where there are some, and the week's problem set. Don't skip the practice. One understands physics by doing problems, and nobody finds that easy at first.

You need algebra, trigonometry, vectors, and a first idea of derivatives and integrals. "Getting ready for physics" covers all of it. MIT's students learn calculus alongside this course, so you don't have to be good at it yet.

The book is one large PDF, and each reading opens it at the right page. It is written for students at MIT, so go slowly, and leave out a derivation that is too much for now.

The videos, the book and the problems belong to MIT OpenCourseWare and are only linked here. The introductions, the questions and their answers were written for these lessons and do not come from MIT.

## Vectors, once more {#l0}

Part: Before you begin

Goal: You can write a vector with unit vectors, and go from size and direction to components and back.

Watch: Six very short videos, and a good test. If they are all familiar, you are ready.
- [Vectors and scalars](https://www.youtube.com/watch?v=5ucfHd8FWKw) (1 min)
- [Adding and subtracting](https://www.youtube.com/watch?v=Jf2PgGInUEk) (2 min)
- [Unit vectors](https://www.youtube.com/watch?v=Bq0fDYtbfBA) (1 min)
- [Size and direction](https://www.youtube.com/watch?v=pW6tqp1zRrg) (1 min)
- [Components](https://www.youtube.com/watch?v=VZm6mxu2xlk) (2 min)
- [From one form to the other](https://www.youtube.com/watch?v=esHLwySu4XU) (2 min)

Topics:
- Unit vectors i, j and k
- Components
- Size and direction

Read: Read how vectors are used and how they are written with components. Leave out the part on rotated coordinate systems.
- [Course book, 3.3: Vectors](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=50)

### Check yourself

Question: A = 3i + 4j. How long is this vector, and in which direction does it point?
Answer: Its length is √(3² + 4²) = 5. Its angle with the x axis has the tangent 4/3, so it is about 53°.

Question: A = 2i − j and B = i + 3j. What are A + B and A − B?
Answer: A + B = 3i + 2j, and A − B = i − 4j. Each component is added or subtracted by itself.

## Position and velocity {#l1}

Part: Week 1: Kinematics

Goal: You can find the velocity from a position that is given as a formula, and tell the average velocity from the velocity at one moment.

Watch: The first videos set up words you will use for the rest of the course. Stop at the worked example and try it before it is solved.
- [What this week is about](https://www.youtube.com/watch?v=i4u7SZjoAs4) (2 min)
- [Coordinates along a line](https://www.youtube.com/watch?v=ErlP_SBcA1s) (3 min)
- [Position](https://www.youtube.com/watch?v=kJxsMnRZXqE) (2 min)
- [Displacement](https://www.youtube.com/watch?v=W1lxlbJ0BZU) (3 min)
- [Average velocity](https://www.youtube.com/watch?v=otGGuHt36XA) (2 min)
- [Velocity at one moment](https://www.youtube.com/watch?v=YdyhDdXaSP4) (6 min)
- [Worked example: derivatives](https://www.youtube.com/watch?v=jtOxRPQDuJs) (3 min)

Topics:
- Position and displacement
- Average velocity
- Velocity as a derivative

Read: Read about position, displacement and velocity. Stop where acceleration begins.
- [Course book, 4.2: Position, Time Interval, Displacement](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=73)

### Check yourself

Question: Something moves along a line from x = 8 m to x = 2 m in 3 seconds. What are its displacement and its average velocity?
Answer: The displacement is 2 m − 8 m = −6 m, and the average velocity −6 m / 3 s = −2 m/s. The minus sign says that it moves towards smaller x.

Question: The position is x = b t³, with b = 2 m/s³. What is the velocity at t = 1 s, and what was the average velocity during that first second?
Answer: dx/dt = 3 b t², which is 6 m/s at t = 1 s. In the first second it goes from 0 to 2 m, so the average is 2 m/s. It is smaller because the thing was slow for most of that second.

## Acceleration {#l2}

Part: Week 1: Kinematics

Goal: You can go from position to velocity to acceleration with derivatives, and all the way back with integrals.

Watch: The last video is long, and the most useful one of the week. It is where the well-known formulas for constant acceleration come from, so you need not learn them by heart.
- [What acceleration is](https://www.youtube.com/watch?v=xZn4l1TSvPQ) (3 min)
- [Acceleration along a line](https://www.youtube.com/watch?v=qxNJGKrx3EY) (4 min)
- [Worked example: acceleration from position](https://www.youtube.com/watch?v=qmCbc9dbwXU) (4 min)
- [Back again: integration](https://www.youtube.com/watch?v=H7xmTMQ265s) (23 min)

Topics:
- Acceleration as a derivative
- What the sign means
- From acceleration back to velocity and position
- Constant acceleration

Read: Read about acceleration, constant acceleration and integration, up to the end of the chapter. The pictures of areas matter most.
- [Course book, 4.4: Acceleration](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=79)

### Check yourself

Question: The acceleration is constant, a. At t = 0 the velocity is v₀ and the position x₀. Find the velocity and the position at time t.
Hint: Integrate twice. Each time, a constant is added.
Answer: v = v₀ + a t, and x = x₀ + v₀ t + ½ a t². The first integral of a is a t plus a constant, which has to be v₀. The integral of that gives v₀ t + ½ a t² plus another constant, x₀.

Question: A car goes 20 m/s and brakes evenly to a stop in 4 s. What is its acceleration, and how far does it still go?
Answer: The acceleration is −20 m/s / 4 s = −5 m/s². The way is the area under the velocity, a triangle: ½ × 4 s × 20 m/s = 40 m.

Question: Does a negative acceleration always mean that something slows down?
Answer: No. It means that the velocity changes towards negative values. If the velocity is negative already, the thing gets faster. It slows down when velocity and acceleration have opposite signs.

## Motion in two dimensions {#l3}

Part: Week 1: Kinematics

Goal: You can take the motion of a thrown ball apart into two simple ones, and put them together again.

Watch: The one great idea here is that the horizontal and the vertical motion don't know of each other. Guess the outcome of the demonstration before you watch it.
- [Position in a plane](https://www.youtube.com/watch?v=Q3v_2znHCvg) (2 min)
- [Velocity in a plane](https://www.youtube.com/watch?v=oOQmu6ICxg4) (6 min)
- [Acceleration in a plane](https://www.youtube.com/watch?v=sgymEX-4FxE) (5 min)
- [Projectile motion](https://www.youtube.com/watch?v=83NmtaE7fEk) (6 min)
- [Demonstration: shooting an apple](https://www.youtube.com/watch?v=_zl4b5MnPF0) (1 min)

Topics:
- Two motions that are independent
- Direction of the velocity
- Projectile motion

Read: Read the chapter up to the part called "Orbit equation". Follow the first worked example with a pencil.
- [Course book, 5.1: Introduction to the Vector Description of Motion in Two Dimensions](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=98)

### Check yourself

Question: One ball is dropped, and at the same moment another is thrown horizontally from the same height. Which lands first, if the air doesn't matter?
Answer: They land together. The vertical motion is the same for both: no velocity at the start, and the acceleration g. The horizontal velocity changes only where the second ball lands.

Question: A ball leaves the ground at 20 m/s, 30° above the horizontal. How long is it in the air, and how far does it get? Take g = 10 m/s².
Answer: The upward part of the velocity is 20 × sin 30° = 10 m/s. It takes 1 s to the top and 1 s down again, so 2 s. The horizontal part is 20 × cos 30° ≈ 17.3 m/s, so it gets about 35 m.

Question: The apple begins to fall at the moment the shot is fired straight at it. Why is it hit all the same?
Answer: Without gravity the shot would reach the apple in a straight line. With gravity, both fall by the same distance ½ g t² in the same time. So at the moment the shot has gone that far, both are the same distance below the line, at the same place.

## Practice: week 1 {#p1}

Part: Week 1: Kinematics

Goal: You can turn a story about motion into a drawing, the drawing into equations, and see whether the result can be right.

Watch: Pause after each problem has been stated, and give it an honest try before you go on.
- [Three questions before starting](https://www.youtube.com/watch?v=5zXYEVWSIsg) (2 min)
- [Shooting the apple, worked out](https://www.youtube.com/watch?v=PQfYJ2TjpEU) (10 min)
- [A braking car](https://www.youtube.com/watch?v=pb5hUGBjS3A) (7 min)
- [Sketch the motion](https://www.youtube.com/watch?v=ZjGjNsmsNBU) (2 min)
- [A pedestrian and a bicycle at a crossing](https://www.youtube.com/watch?v=SjK2lmRFxc4) (14 min)

Topics:
- 1. Car and bicycle rider
- 2. Elevator trip
- 3. Rocket launch
- 4. Throw and catch
- 5. Vertical collision

Read: Two problems done thoroughly are worth more than five done in passing. Begin with the elevator: draw its velocity against time before you calculate anything. The sheet has no answers, so compare what you find with the results below.
- [Problem Set 1](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset1_new.pdf)

### Check yourself

Question: Problem 1, the car and the bicycle: how fast is the cyclist?
Hint: When does the car stop, and where?
Answer: 15 m/s. After t₁ the car's velocity is 12 − 3 (t − 1)², in m/s, which is zero at t₂ = 3 s. In the first second the car goes 12 m. In the next 2 s it would go 24 m, but braking takes away the integral of 3 (t − 1)², which is (t − 1)³ = 2³, so 8 m. By then it has gone 12 m + 24 m − 8 m = 28 m. The cyclist began 17 m behind it and so has gone 45 m in 3 s.

Question: Problem 2, the elevator: what is its acceleration?
Answer: a = h / (5 T²). The velocity against time is a trapezoid, 6T long below, 4T long above, and a T high. Its area is the height h, so h = 5 a T². The units fit: a length divided by a time squared.

## Newton's three laws {#l4}

Part: Week 2: Newton's laws

Goal: You can say what each law claims, and name the partner of any force.

Watch: You have probably heard these laws before. Watch for what they do not say: nothing about force being needed to keep a thing moving.
- [What this week is about](https://www.youtube.com/watch?v=yLb_a1EE888) (2 min)
- [First and second law](https://www.youtube.com/watch?v=89SjJv30kGU) (4 min)
- [Third law](https://www.youtube.com/watch?v=4K539RaRDXU) (7 min)
- [Reference frames](https://www.youtube.com/watch?v=QCA3zOe2xdA) (9 min)
- [Frames in which the laws fail](https://www.youtube.com/watch?v=z0xyQKalezI) (5 min)

Topics:
- First law: motion without force
- Second law: force and acceleration
- Third law: forces come in pairs
- In which frames the laws hold

Read: The chapter is short; read all of it. The part on how mass is measured can be skimmed.
- [Course book, 7.1: Force and Quantity of Matter](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=131)

### Check yourself

Question: A puck slides over very smooth ice in a straight line, at a steady speed. What is the total force on it?
Answer: Zero. The velocity does not change, so there is no acceleration, and by the second law no total force. Its weight and the push of the ice are both there, but they cancel.

Question: A truck hits a fly. Which of the two pushes harder on the other?
Answer: Neither. By the third law the two forces are equally large. What differs is what they do: the same force gives the tiny mass of the fly an enormous acceleration, and the truck almost none.

Question: A book lies on a table. Is the push of the table on the book the partner of the book's weight?
Answer: No. The two forces of a pair always act on two different things. The partner of the Earth's pull on the book is the book's pull on the Earth. The partner of the table's push on the book is the book's push on the table. That weight and push are equally large here follows from the second law, because the book is at rest.

## Gravity {#l5}

Part: Week 2: Newton's laws

Goal: You can work out the gravity of a planet from its mass and its radius, and say why all things fall alike.

Watch: The law itself is simple. In the worked example, notice that the pulls of several bodies are added as vectors.
- [The law of gravitation](https://www.youtube.com/watch?v=NiCMMn12CIs) (7 min)
- [Worked example: several bodies](https://www.youtube.com/watch?v=_mqFIqnCPak) (9 min)
- [Where g comes from](https://www.youtube.com/watch?v=gl9c9qJRqcM) (5 min)

Topics:
- The law of gravitation
- Adding the pulls of several bodies
- Where g comes from

Read: A few pages, on gravity in general and on gravity near the ground. Stop where electric charge begins.
- [Course book, 8.2.1: Universal Law of Gravitation](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=144)

### Check yourself

Question: Two bodies are moved to twice their distance. What happens to the force between them?
Answer: It becomes a quarter of what it was, because the distance is squared in the law and stands below the line.

Question: A planet has the mass of the Earth but only half its radius. How large is g there?
Answer: Four times as large as here, about 39 m/s². From G M m / R² = m g follows g = G M / R². Halving R makes R² four times smaller.

Question: Why do a heavy and a light stone fall with the same acceleration?
Answer: The heavier one is pulled harder, but it is also harder to accelerate, in the same proportion. In m g = m a the mass cancels. That it cancels so exactly is remarkable, and it was the starting point of Einstein's theory of gravity.

## Contact and friction {#l6}

Part: Week 2: Newton's laws

Goal: You can find the normal force and the friction in simple cases, and know that static friction is only as large as it has to be.

Watch: Only two videos. Take your time over the second: the inequality in the law of static friction is where most mistakes happen.
- [Forces where things touch](https://www.youtube.com/watch?v=IV9NhNIrrDw) (3 min)
- [Static friction](https://www.youtube.com/watch?v=mLLUgcvQLgY) (3 min)

Topics:
- Normal force
- Kinetic friction
- Static friction and its largest value

Read: Read about contact forces and friction, up to free-body diagrams. These you will meet in the practice.
- [Course book, 8.3: Constraint Forces](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=147)

### Check yourself

Question: A box of 10 kg stands on a floor with a coefficient of static friction of 0.5. You push it with 20 N and it doesn't move. How large is the friction?
Answer: 20 N. The box is at rest, so the friction is just as large as your push. The product 0.5 × 10 kg × 9.8 m/s² = 49 N is only the largest friction there can be. The box starts to slide when you push harder than that.

Question: What is the normal force on a block of mass m on a slope with the angle θ?
Answer: m g cos θ, if nothing else pushes on it. The block does not move away from the slope or into it, so the normal force balances the part of the weight that presses on the slope. It is not simply m g.

Question: You tilt a board slowly until the block on it begins to slide. What does this angle tell you?
Answer: The coefficient of static friction. Just before the block slides, m g sin θ = μ m g cos θ, so μ = tan θ. The mass has cancelled: a heavier block of the same kind slides at the same angle.

## Ropes, pulleys and springs {#l7}

Part: Week 2: Newton's laws

Goal: You know what tension is, and can write down the second law for each part of a system tied together by a rope.

Watch: In the video on pulleys, notice the order: a drawing of the forces on each body by itself, then one equation for each, and only then the algebra.
- [Pushing, pulling and tension](https://www.youtube.com/watch?v=RBaBEjzMr4E) (4 min)
- [The ideal rope](https://www.youtube.com/watch?v=CfBeCHrQj_U) (5 min)
- [Solving pulley systems](https://www.youtube.com/watch?v=dHMGV_WOG7w) (10 min)
- [Springs: Hooke's law](https://www.youtube.com/watch?v=rCP_-Wuikwo) (6 min)

Topics:
- Tension
- The ideal rope
- One drawing and one equation for each body
- Hooke's law

Read: The first is a few pages on springs. The second is on ropes; stop where it goes on to ropes that have a mass, which comes in week 4.
- [Course book, 8.1.1: Hooke's Law](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=140)
- [Course book, 8.5: Tension in a Rope](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=155)

### Check yourself

Question: Two people pull on the ends of a rope with 100 N each, in opposite directions. What is the tension in the rope?
Answer: 100 N, not 200 N. Think of one person and a wall instead: the wall also pulls with 100 N, and for the rope there is no difference.

Question: A spring gets 2 cm longer when you pull it with 4 N. With what force do you have to pull to make it 3 cm longer?
Answer: 6 N. The spring constant is k = 4 N / 0.02 m = 200 N/m, and 200 N/m × 0.03 m = 6 N. Force and stretch grow in the same proportion, as long as the spring isn't overstretched.

Question: Why may we say that the tension is the same everywhere in an ideal rope?
Answer: Because such a rope has no mass. For any piece of it, the difference of the pulls at its two ends equals mass times acceleration. With no mass, this difference is zero, even when the rope accelerates.

## Practice: week 2 {#p2}

Part: Week 2: Newton's laws

Goal: You can draw all the forces on one body, without leaving one out and without inventing one.

Watch: The drawing decides whether the solution will be right. Make your own before you see theirs.
- [A sliding block](https://www.youtube.com/watch?v=7WDiK3flILc) (6 min)
- [Stacked blocks](https://www.youtube.com/watch?v=63U4_OxohOw) (8 min)
- [A window washer](https://www.youtube.com/watch?v=XeTsZhYHY_E) (10 min)

Topics:
- 1. Stacked blocks
- 2. Accelerating truck and suspended bucket
- 3. A wedge against a wall
- 4. Dragging two blocks
- 5. Blocks and springs

Read: Start with the bucket behind the truck, then do the stacked blocks. In each, ask which force makes this body accelerate.
- [Problem Set 2](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset2.pdf)

### Check yourself

Question: Problem 1, the stacked blocks: how large may the force be? Take g = 9.8 m/s².
Hint: Which force accelerates the lower block?
Answer: About 16 N. Only friction accelerates the lower block, and it can be at most 0.5 × 2.2 kg × 9.8 m/s² ≈ 10.8 N. So the lower block's acceleration is at most 10.8 N / 4.8 kg ≈ 2.25 m/s². Both blocks together, 7.0 kg, then need 7.0 × 2.25 ≈ 15.7 N.

Question: Problem 2, the bucket behind the truck: at which angle from the vertical does the rope hang, and what is the tension?
Answer: tan θ = a / g, and T = M √(g² + a²). The upward part of the tension carries the weight, T cos θ = M g. The part along the road accelerates the bucket, T sin θ = M a. If a = 0, the rope hangs straight down and T = M g, as it should.

## Describing motion in a circle {#l8}

Part: Week 3: Circular motion

Goal: You can describe a point on a circle with an angle, and find its velocity from the rate at which the angle changes.

Watch: Polar coordinates look strange because their unit vectors turn with the moving point. That is exactly what makes them useful.
- [What this week is about](https://www.youtube.com/watch?v=dlJtUvRaGdE) (1 min)
- [Polar coordinates](https://www.youtube.com/watch?v=uo86ir31pn0) (4 min)
- [Position and velocity on a circle](https://www.youtube.com/watch?v=S9_Oe51XkVY) (6 min)
- [Angular velocity](https://www.youtube.com/watch?v=q785KV5ZIN0) (6 min)

Topics:
- Polar coordinates and their unit vectors
- Angular velocity
- Speed = radius × angular velocity

Read: Read about velocity and angular velocity for motion in a circle. Stop where the acceleration begins.
- [Course book, 6.2: Circular Motion: Velocity and Angular Velocity](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=114)

### Check yourself

Question: A point moves on a circle of radius 2 m with an angular velocity of 3 rad/s. How fast is it, and in which direction does it go?
Answer: 2 m × 3 rad/s = 6 m/s, always along the tangent, at a right angle to the radius.

Question: The unit vectors i and j always stay the same. What about the two unit vectors of polar coordinates?
Answer: They have the length 1 at all times, but their directions change as the point moves on. One points from the center to the point, the other at a right angle to it, the way the angle grows. So they have derivatives that aren't zero, and this is where the acceleration comes from.

Question: The Earth turns once a day. Estimate how fast a point on the equator moves. The Earth's radius is 6400 km.
Answer: About 470 m/s, faster than sound. ω = 2π / 86 400 s ≈ 7.3 × 10⁻⁵ rad/s, and this times 6.4 × 10⁶ m gives about 465 m/s.

## Going round at a steady speed {#l9}

Part: Week 3: Circular motion

Goal: You can explain why a thing that goes round at a steady speed is accelerating, and how much.

Watch: Draw two velocity arrows a short time apart, and the difference between them, before you watch the second video.
- [Uniform circular motion](https://www.youtube.com/watch?v=emrHcqEvXpw) (4 min)
- [Which way the acceleration points](https://www.youtube.com/watch?v=l_NW5pPXhg4) (4 min)

Topics:
- Why there is an acceleration
- Its size: v²/r, or ω² r
- Its direction: to the center
- Period and frequency

Read: A few pages, with the drawing that shows why the acceleration points to the center.
- [Course book, 6.4: Period and Frequency for Uniform Circular Motion](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=119)

### Check yourself

Question: A car goes round a bend with a radius of 50 m at a steady 10 m/s. What is its acceleration?
Answer: v² / r = 100 / 50 = 2 m/s², towards the center of the bend. The speed doesn't change, but the direction of the velocity does.

Question: How does this acceleration change if the car takes the same bend twice as fast?
Answer: It becomes four times as large. The velocity is twice as large, and it also turns twice as fast.

## Speeding up on a circle {#l10}

Part: Week 3: Circular motion

Goal: You can split the acceleration on a circle into a part along the way and a part towards the center.

Watch: The worked example is the same integration as in week 1, only with angles in place of positions.
- [Acceleration on a circle](https://www.youtube.com/watch?v=_0PrwAbgoMA) (4 min)
- [Angular acceleration](https://www.youtube.com/watch?v=prCwfSiWuq0) (6 min)
- [Worked example: angle from angular acceleration](https://www.youtube.com/watch?v=lufK0UlJ7aE) (5 min)

Topics:
- The part along the way: r α
- The part to the center: r ω²
- Angular acceleration
- The same integrals as before, with angles

Read: The first is on the two parts of the acceleration, the second on angular velocity and acceleration as vectors.
- [Course book, 6.3: Circular Motion: Tangential and Radial Acceleration](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=117)
- [Course book, 6.5: Angular Velocity and Angular Acceleration](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=122)

### Check yourself

Question: A merry-go-round starts to turn, faster and faster. Which way does your acceleration point?
Answer: Partly forward along the circle, because you get faster, and partly to the center, because your direction changes. At the very start only the forward part is there. As the merry-go-round speeds up, the part to the center takes over.

Question: A wheel begins at rest and has a constant angular acceleration of 2 rad/s². How fast does it turn after 3 s, and through what angle has it gone?
Answer: ω = α t = 6 rad/s, and the angle is ½ α t² = 9 rad, almost one and a half turns. These are the formulas for constant acceleration along a line, with other letters.

## Forces that keep things in a circle {#l11}

Part: Week 3: Circular motion

Goal: You can find which real force keeps something on its circle, and use the second law along the radius.

Watch: There is no special "centripetal force". In every example, ask which ordinary force is doing the job.
- [The second law on a circle](https://www.youtube.com/watch?v=tniGFmPQc0E) (3 min)
- [Worked example: a banked turn](https://www.youtube.com/watch?v=ofgusnhQ07Q) (8 min)
- [Demonstration: a rotating bucket](https://www.youtube.com/watch?v=WLHAaaGHfe8) (1 min)

Topics:
- The second law along the radius
- Which force does the job
- The banked turn
- Looping without falling

Read: Read about the Moon's orbit and Kepler's third law, then look at the worked examples.
- [Course book, 9.1: Introduction Newton's Second Law and Circular Motion](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=192)

### Check yourself

Question: Why should you never draw a "centripetal force" beside weight, tension and friction?
Answer: Because it isn't another force. It is a name for what the real forces along the radius add up to. If you draw it as well, you count the same thing twice.

Question: A bucket of water is swung in a vertical circle with a radius of 1 m. How fast must it at least be at the top, so that the water stays in?
Answer: About 3.1 m/s. At the lowest possible speed, the weight alone supplies the acceleration to the center: m g = m v² / r, so v = √(g r) = √9.8 m/s. If it is faster, the bottom of the bucket pushes as well. If it is slower, the water falls out of the circle.

Question: A road is banked so that a car can take the bend without any friction. Does the right speed depend on the mass of the car?
Answer: No. For the angle θ and the radius r, tan θ = v² / (r g), and the mass has cancelled. A truck and a motorcycle fit the same bank at the same speed.

## Practice: week 3 {#p3}

Part: Week 3: Circular motion

Goal: You can choose the direction to the center as one of your axes, and get everything from there.

Watch: One short problem on an orbit.
- [The radius of an orbit](https://www.youtube.com/watch?v=gEX7MjWwocE) (4 min)

Topics:
- 1. Bead on a rotating hoop
- 2. Banked turn
- 3. Tetherball breaking off
- 4. Two boxes around a shaft
- 5. Satellite
- 6. A coin on a rotating disk

Read: Begin with the coin on the disk and the satellite. The bead on the hoop is harder, and has a surprise in it.
- [Problem Set 3](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset3.pdf)

### Check yourself

Question: Problem 1, the bead on the hoop: how fast must the hoop turn, if the bead is to stay at the angle θ? And below which speed does it stay at the bottom?
Hint: The bead goes in a circle of radius R sin θ, not R.
Answer: ω = √(g / (R cos θ)), and it stays at the bottom below ω₀ = √(g / R). Call the push of the hoop on the bead N. Without friction it points to the center of the hoop, so it makes the angle θ with the vertical. Upwards, N cos θ = m g. Towards the axis, N sin θ = m ω² R sin θ. Dividing gives cos θ = g / (ω² R). A cosine can't be larger than 1, so for slower turning there is no such angle, and only the bottom is left.

## Pulleys and constraints {#l12}

Part: Week 4: Drag, constraints and ropes

Goal: You can turn "the rope doesn't get longer" into an equation, and solve a system of several bodies.

Watch: One problem, taken apart into steps, and then a second one. Count the unknown quantities and the equations: when both numbers are the same, the physics is done and the rest is algebra.
- [What this week is about](https://www.youtube.com/watch?v=0mGd0JUmgm8) (2 min)
- [Setting up the equations](https://www.youtube.com/watch?v=FNOfxJxceIM) (10 min)
- [The condition from the rope](https://www.youtube.com/watch?v=gWLC3r6EHl0) (7 min)
- [Another way to see the condition](https://www.youtube.com/watch?v=GuiIyYbI0HM) (4 min)
- [Solving the equations](https://www.youtube.com/watch?v=lw9W32ezQhM) (4 min)
- [Worked example: two blocks and two pulleys](https://www.youtube.com/watch?v=3V5y9uq5au0) (9 min)

Topics:
- One equation for each body
- The length of the rope as a condition
- As many equations as unknowns
- Testing the result with extreme cases

Read: One worked example of four pages, with three blocks and two pulleys. Cover the solution, and first write down for yourself how the accelerations belong together.
- [Course book, Example 8.9: Pulleys and Ropes Constraint Conditions](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=177)

### Check yourself

Question: One end of a rope is fixed to the ceiling. The rope runs down, under a hanging pulley, and up to your hand. You raise your hand by 1 m. How far does the pulley rise?
Answer: Half a meter. The pulley hangs on two pieces of rope, and the meter you take away is shared between them. So the accelerations have the same relation: that of your hand is twice that of the pulley.

Question: Two blocks, m₁ and the heavier m₂, hang on a rope over a light pulley without friction. Their acceleration is a = g (m₂ − m₁) / (m₂ + m₁). Test this formula with two extreme cases.
Answer: If the masses are the same, a = 0, as it should be: nothing favors one side. If m₁ = 0, a = g: the other block simply falls. A formula that fails such a test is wrong. One that passes may still be wrong, but far less often.

## Ropes that have a mass {#l13}

Part: Week 4: Drag, constraints and ropes

Goal: You can cut a body into small pieces, write the second law for one piece, and add everything up with an integral.

Watch: The method matters more than the rope. You will use it for rods, disks and rockets. The demonstration shows why a sailor can hold a ship with a rope wrapped around a post.
- [A rope between two trees](https://www.youtube.com/watch?v=9NS0JcjNdp4) (4 min)
- [A massive rope, piece by piece](https://www.youtube.com/watch?v=NBOL5X13UFY) (16 min)
- [Small pieces](https://www.youtube.com/watch?v=cadbtBS5qf4) (1 min)
- [Density](https://www.youtube.com/watch?v=5QKJG0FZTio) (1 min)
- [Demonstration: a rope around a post](https://www.youtube.com/watch?v=Veyh-DhI8lE) (1 min)
- [The method in short](https://www.youtube.com/watch?v=vUg50UI1aqs) (1 min)

Topics:
- A small piece and the forces at its two ends
- Mass per length
- From a small piece to an equation
- What the ends tell

Read: Two pages that find the tension in a hanging rope with a small piece of it. Compare the steps with those in the video.
- [Course book, 8.5.2: Continuous Systems and Newton's Second Law as a Differential Equation](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=163)

### Check yourself

Question: A rope with the mass M and the length L hangs from the ceiling. How large is the tension at a height y above its lower end?
Answer: M g y / L. At each place the rope has to carry only what hangs below it, and that is the part y / L of the whole. At the lower end the tension is zero, and at the ceiling it is M g.

Question: A heavy rope hangs between two trees. Can you pull it so tight that it is quite straight?
Answer: No. The two ends have to carry its weight, so each must pull a little upwards: 2 T sin θ = m g, where θ is the angle between the rope and the horizontal at its ends. As θ goes to zero, the tension T would have to grow without limit. (The video measures the angle from the tree, so there it is 2 T cos θ = m g.)

## Drag {#l14}

Part: Week 4: Drag, constraints and ropes

Goal: You can explain why falling things reach a final speed, and find it.

Watch: The equations here have the velocity on both sides, so a new trick is needed: bring everything with v to one side and everything with t to the other.
- [What resists motion in air and water](https://www.youtube.com/watch?v=30Ww1HsRblM) (5 min)
- [Slow motion: drag grows with v](https://www.youtube.com/watch?v=JTePtoM_MeM) (8 min)
- [Fast motion: drag grows with v²](https://www.youtube.com/watch?v=flwYlUfw4WU) (11 min)

Topics:
- Drag at low and at high speed
- Final speed
- Separating the variables

Read: A few pages on drag in fluids.
- [Course book, 8.6: Drag Forces in Fluids](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=165)

### Check yourself

Question: A skydiver falls at a steady speed. How large is the drag, and what is the acceleration?
Answer: The drag is as large as the weight, and the acceleration is zero. To fall at a steady speed no total force is needed.

Question: Two balls have the same size and surface, but one is four times as heavy. The drag grows with v². How do their final speeds compare?
Answer: The heavier one falls twice as fast at the end. The drag has to equal the weight, so v² must be four times as large, and v twice as large.

Question: A boat glides on with its motor off, and the drag is k v. How does its speed change?
Answer: It gets smaller by the same fraction in each equal stretch of time: v = v₀ e^(−k t / m). After the time m / k, about 37% of the speed is left. In this model the boat never quite stops, but it still gets only a certain distance, v₀ m / k.

## Practice: week 4 {#p4}

Part: Week 4: Drag, constraints and ropes

Goal: You can handle a problem with several bodies, or with a force that depends on the speed, without losing your way.

Topics:
- 1. Block and pulley system
- 2. Velocity dependent force
- 3. Tension in a massive rotating rope with an object
- 4. Tension in a rope wrapped around a rod
- 5. Drag force at low speeds
- 6. Two pulleys, two strings and two blocks

Read: Problems 1 and 5 are the ones to do first. Problems 3 and 4 use the method with small pieces.
- [Problem Set 4](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset4.pdf)

### Check yourself

Question: Problem 1, the block on the slope and the hanging pulley: what is the smallest m₂ for which block 1 just slides up?
Hint: How many pieces of string carry the second block?
Answer: m₂ = 2 m₁ (sin θ + μ cos θ), where θ is the angle of the slope and μ the coefficient of static friction. Two pieces of string carry block 2, so T = m₂ g / 2. When block 1 is about to move up, friction points down the slope, and T = m₁ g sin θ + μ m₁ g cos θ. For the largest m₂ at which it just slides down, the sign before μ changes.

## Momentum and impulse {#l15}

Part: Week 5: Momentum

Goal: You can find the force of an impact from the change in momentum, and explain why the forces inside a system cancel.

Watch: Momentum has a direction. In the video with the bouncing ball, look closely at the signs.
- [What this week is about](https://www.youtube.com/watch?v=n1cXiw3s72k) (2 min)
- [Momentum and impulse](https://www.youtube.com/watch?v=1GvCIlHihEA) (7 min)
- [Impulse is a vector](https://www.youtube.com/watch?v=xtpW7fw8s34) (3 min)
- [Worked example: a bouncing ball](https://www.youtube.com/watch?v=bEpq3yjismU) (7 min)
- [The momentum of many particles](https://www.youtube.com/watch?v=sxv80X2jQYQ) (5 min)
- [Forces on a system](https://www.youtube.com/watch?v=Cslq_ZYdYwE) (9 min)

Topics:
- Momentum: mass × velocity
- Impulse: force added up over time
- Forces inside and outside a system

Read: Read about momentum and impulse, and on through systems of particles. Stop where the center of mass begins.
- [Course book, 10.2: Momentum (Quantity of Motion) and Average Impulse](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=215)

### Check yourself

Question: A ball of 0.2 kg hits a wall at 10 m/s and comes back at 10 m/s. How large is the change of its momentum?
Answer: 4 kg m/s, away from the wall. Its momentum was 2 kg m/s towards the wall and is 2 kg m/s away from it afterwards. The answer isn't zero, because the direction counts.

Question: The ball touched the wall for one hundredth of a second. How large was the force, on average?
Answer: 4 kg m/s / 0.01 s = 400 N. This is also how an airbag helps: the change in momentum is the same, but it takes longer, so the force is smaller.

Question: Why can the forces between the parts of a system never change its total momentum?
Answer: By the third law they come in pairs that are equal and opposite, and both of a pair are inside the system. What one part gains, the other loses. Only a force from outside can change the total.

## When momentum stays the same {#l16}

Part: Week 5: Momentum

Goal: You can tell whether momentum is conserved, and use it to compare "before" with "after".

Watch: Make it a habit to draw two pictures, one before and one after, with an arrow for each velocity.
- [When momentum is constant](https://www.youtube.com/watch?v=Vg8t8_IOHDg) (6 min)
- [Pictures of before and after](https://www.youtube.com/watch?v=w7z_z-lucyU) (5 min)

Topics:
- Choosing the system
- No force from outside
- Before and after

Read: A short part of the chapter, on systems that are left alone.
- [Course book, 10.7: Constancy of Momentum and Isolated Systems](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=225)

### Check yourself

Question: Two skaters stand on ice and push each other away. One has a mass of 60 kg, the other of 40 kg. The lighter one glides off at 3 m/s. What does the other do?
Answer: The heavier one glides the other way at 2 m/s. The total momentum was zero and remains zero: 40 × 3 = 60 × 2.

Question: A falling ball gets faster, so its momentum is not conserved. What has to be in the system for the total momentum to be conserved?
Answer: The Earth. The ball pulls the Earth up as strongly as the Earth pulls the ball down. The Earth gains the same momentum the other way, but with its mass, nobody can notice the speed.

Question: During a crash, friction and gravity act as well. Why may we still use the conservation of momentum to compare just before with just after?
Answer: Because a crash is so short. A force changes momentum by force times time, and in a few hundredths of a second ordinary forces hardly change anything, while the huge forces of the crash are inside the system.

## Center of mass {#l17}

Part: Week 5: Momentum

Goal: You can find the center of mass of a few bodies or of a rod, and say what moves it.

Watch: The last two videos hold the reason why this course may treat a car or a person as a point.
- [What the center of mass is](https://www.youtube.com/watch?v=ol1COj0LACs) (5 min)
- [Worked example: three objects](https://www.youtube.com/watch?v=-b0dFcebPcs) (7 min)
- [A body without gaps](https://www.youtube.com/watch?v=e548hRYcXlg) (3 min)
- [Worked example: a rod](https://www.youtube.com/watch?v=CFh3gu-z_rc) (6 min)
- [How the center of mass moves](https://www.youtube.com/watch?v=QPV-DmpGXeQ) (4 min)
- [A whole system as one point](https://www.youtube.com/watch?v=xxGA-7soXiw) (4 min)

Topics:
- The average position, weighted with mass
- From a sum to an integral
- Only forces from outside move it

Read: Read about the center of mass and how it moves.
- [Course book, 10.5: Center of Mass](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=220)

### Check yourself

Question: A mass of 1 kg is at x = 0, and one of 3 kg at x = 4 m. Where is the center of mass?
Answer: At x = 3 m. (1 × 0 + 3 × 4) / (1 + 3) = 3. It is closer to the larger mass.

Question: A firework rocket bursts at the top of its path. What does the center of mass of all the pieces do, if we ignore the air?
Answer: It goes on along the same parabola as if nothing had happened, until the first piece lands. The explosion has only forces inside the system. The only force from outside is gravity, as before.

Question: You stand at the back of a small boat on still water, and walk to the front. What happens?
Answer: The boat moves backwards. Hardly any force acts from outside, so the center of mass of you and the boat stays where it is. When you step out at the front, the landing may be farther away than you thought.

## Practice: week 5 {#p5}

Part: Week 5: Momentum

Goal: You can tell in which part of a story momentum is conserved, and use other tools for the rest.

Topics:
- 1. Stopping a bullet
- 2. Acrobat and clown
- 3. Compressive strength of bones
- 4. Center of mass of a rod
- 5. Two particles colliding

Read: Most of these stories have several chapters. Write down where one ends and the next begins, and ask for each what stays the same.
- [Problem Set 5](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset5.pdf)

### Check yourself

Question: Problem 1, the bullet: how fast must it at least be, for the block to fall off the edge?
Answer: u = ((m₁ + m₂) / m₁) √(2 μ g d). In the collision, momentum is conserved: m₁ u = (m₁ + m₂) v. After that, friction slows the block with the acceleration μ g, so to slide the distance d it needs v² = 2 μ g d.

Question: Problem 2, the acrobat and the clown: how high do they get?
Answer: h₀ + (m_A / (m_A + m_B))² × (v₀² − 2 g h₀) / (2 g). Going up, the acrobat has v² = v₀² − 2 g h₀ left at the height h₀. Grabbing the clown takes only a moment, so momentum is conserved there, and the speed falls by the factor m_A / (m_A + m_B). With this new speed, both rise a little more.

## Seen from something that moves {#l18}

Part: Week 6: Rockets and flowing mass

Goal: You can change from one frame of reference to another, and keep them apart in a calculation.

Watch: Short videos. In each, note in which frame a velocity is meant. Almost every mistake with recoil comes from mixing two frames.
- [What this week is about](https://www.youtube.com/watch?v=D2lW7o32fzk) (1 min)
- [Relative velocity](https://www.youtube.com/watch?v=sN-m5WkbMyI) (2 min)
- [Setting up a recoil problem](https://www.youtube.com/watch?v=L5jhg4q1Xvo) (6 min)
- [Solved from the ground](https://www.youtube.com/watch?v=7TljYDljC5w) (3 min)
- [Solved from the moving cart](https://www.youtube.com/watch?v=V-fy33vi-64) (2 min)

Topics:
- Adding velocities
- Recoil
- In which frame is this velocity meant?

Read: Read how velocities are added, and look at the worked examples after it.
- [Course book, 11.2: Galilean Coordinate Transformations](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=236)

### Check yourself

Question: A train goes 30 m/s. A passenger walks to the back of the train at 1 m/s. How fast is the passenger, seen from the ground?
Answer: 29 m/s, forward. The velocity as seen from the ground is that of the train plus that of the passenger in the train: 30 + (−1).

Question: A person of mass m stands on a cart of mass M that is at rest and can roll freely. The person jumps off with the speed u, measured from the cart as it rolls away. How fast does the cart move?
Hint: From the ground, how fast is the person?
Answer: V = m u / (m + M). Seen from the ground, the person moves with u − V and the cart with V the other way. The total momentum stays zero: m (u − V) = M V. The tempting answer m u / M mixes the two frames.

## Rockets {#l19}

Part: Week 6: Rockets and flowing mass

Goal: You can derive the equation for a rocket, and say what limits its speed.

Watch: One long problem in seven parts. The key is in the second video: look at the rocket and the bit of fuel together, just before and just after it is burned.
- [Setting up the problem](https://www.youtube.com/watch?v=YGR5_Hf9dDg) (4 min)
- [Pictures of before and after](https://www.youtube.com/watch?v=7Mv5hT1nugQ) (5 min)
- [How the masses are related](https://www.youtube.com/watch?v=Xsg27_uGVZA) (3 min)
- [The rocket equation](https://www.youtube.com/watch?v=uua2hbbp7h4) (6 min)
- [Thrust, and forces from outside](https://www.youtube.com/watch?v=SLPRYIb7RdI) (3 min)
- [A rocket far from everything](https://www.youtube.com/watch?v=UPnqIKBAMaQ) (5 min)
- [A rocket that takes off](https://www.youtube.com/watch?v=9VJetX_EQqs) (5 min)

Topics:
- What a rocket pushes against
- Rocket and fuel as one system
- Thrust
- Final speed and the ratio of masses

Read: Read about rocket propulsion, up to the end of the chapter.
- [Course book, 12.3: Rocket Propulsion](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=263)

### Check yourself

Question: In empty space there is nothing to push against. How can a rocket get faster there?
Answer: It pushes against its own exhaust. It throws gas backwards, and the gas pushes the rocket forward. The total momentum of rocket and gas stays the same.

Question: Far from everything, a rocket starts from rest and burns fuel until its mass is 1/e of what it was, about 37%. The exhaust leaves with the speed u, seen from the rocket. How fast is the rocket now?
Answer: As fast as its exhaust, u. The speed gained is u × ln(mass before / mass after), and ln(e) = 1.

Question: How much fuel does it need to get twice as fast as that?
Answer: The mass before must be e² ≈ 7.4 times the mass after, so about 86% of the rocket has to be fuel. Each further gain of u multiplies the mass by e again. This is why rockets are mostly fuel, and why they drop empty stages.

## Practice: week 6 {#p6}

Part: Week 6: Rockets and flowing mass

Goal: You can write down momentum "now" and "a moment later" for a system that gains or loses mass.

Watch: Two more problems of the same kind, worked out.
- [A rocket sled](https://www.youtube.com/watch?v=dvWKCH0ocu8) (3 min)
- [A snowplow](https://www.youtube.com/watch?v=nWaoEjE8a8M) (8 min)

Topics:
- 1. Rowing across the river
- 2. Astronauts playing catch
- 3. Multi-stage rocket in empty space
- 4. Falling drop
- 5. Moving vehicle and falling rain

Read: The river is a warm-up. In problems 4 and 5, decide first what belongs to your system, and don't let anything enter or leave it unnoticed.
- [Problem Set 6](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset6.pdf)

### Check yourself

Question: Problem 1, the river: how fast is the student seen from the bank, how long does the crossing take, and how far down the river does it end?
Answer: About 1.1 m/s, 1600 s, and 1600 m. The two velocities are at right angles, so √(1.0² + 0.5²) ≈ 1.12 m/s. Only the 0.5 m/s across the river count for the crossing: 800 m / 0.5 m/s = 1600 s. In that time the water carries the boat 1.0 m/s × 1600 s downstream.

## Work and kinetic energy {#l20}

Part: Week 7: Energy and work

Goal: You can find the work done by a force along a line, and the change in speed that follows from it.

Watch: The fifth and sixth videos show where ½ m v² comes from: it is what one gets by adding up force along the way instead of over time.
- [What this week is about](https://www.youtube.com/watch?v=0qEIs6ie2q8) (2 min)
- [Kinetic energy](https://www.youtube.com/watch?v=efpiHD_2O8E) (3 min)
- [Work by a constant force](https://www.youtube.com/watch?v=d9ugFckUBcg) (4 min)
- [Work by a force that changes](https://www.youtube.com/watch?v=QAdiRwOLl0A) (6 min)
- [Adding up over time or along the way](https://www.youtube.com/watch?v=m8_3VwHy7tE) (5 min)
- [Work changes kinetic energy](https://www.youtube.com/watch?v=TF93gm1_O8M) (2 min)
- [Power](https://www.youtube.com/watch?v=FSW9EQNZvxI) (1 min)

Topics:
- Kinetic energy
- Work as an area
- Work changes kinetic energy
- Power

Read: Read from kinetic energy to power. The first pages of the chapter, on energy in general, are worth it if you have time.
- [Course book, 13.2: Kinetic Energy](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=276)

### Check yourself

Question: A car goes twice as fast. How much longer is the distance it needs to brake, with the same force?
Answer: Four times as long. The brakes have to take away ½ m v², which is four times as large. The work is force times distance, and the force is the same.

Question: You carry a heavy box across a level room at a steady speed. How much work do you do on the box?
Answer: None, in the sense of physics. You push upwards and the box moves sideways, so there is no force along the way, and its kinetic energy stays the same. Your muscles get tired for reasons of their own.

Question: A person of 70 kg climbs 3 m of stairs in 6 s. How large is the power needed?
Answer: About 340 W. The work against gravity is 70 kg × 9.8 m/s² × 3 m ≈ 2060 J, and divided by 6 s this is about 343 W.

## Work in two and three dimensions {#l21}

Part: Week 7: Energy and work

Goal: You can use the scalar product to find work when force and motion have different directions.

Watch: The first two videos are mathematics, and short. After them, work in space is no harder than along a line.
- [The scalar product](https://www.youtube.com/watch?v=2TZa151GC-0) (8 min)
- [The scalar product with components](https://www.youtube.com/watch?v=CsHQ35j_1kY) (5 min)
- [Kinetic energy as a scalar product](https://www.youtube.com/watch?v=zLGu1dlP0UY) (2 min)
- [Work in space](https://www.youtube.com/watch?v=oQqskrRWGco) (5 min)
- [Work and kinetic energy in space](https://www.youtube.com/watch?v=i2_731Gi9bg) (6 min)
- [Worked example: down a ramp](https://www.youtube.com/watch?v=ykwNGB9kuaA) (6 min)

Topics:
- The scalar product
- Only the part along the way counts
- Work along any path

Read: Read about the scalar product and about work along any path. Leave out cylindrical coordinates.
- [Course book, 13.8: Work and the Scalar Product](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=292)

### Check yourself

Question: What is the scalar product of 2i + j and 3i − 4j? Is the angle between them smaller or larger than 90°?
Answer: 2 × 3 + 1 × (−4) = 2. It is positive, so the angle is smaller than 90°. If it were zero, they would be at a right angle.

Question: A block slides down a ramp. How much work does the normal force do?
Answer: None. It is always at a right angle to the motion, so the scalar product is zero at every step.

Question: A block slides from rest down a ramp of height h, without friction. Does its final speed depend on how steep the ramp is?
Answer: No. Gravity does the work m g h on every ramp of this height, so v = √(2 g h). On a steep ramp it only gets there sooner. With friction, the angle would matter.

## Does the path matter? {#l22}

Part: Week 7: Energy and work

Goal: You can tell forces for which only the beginning and the end count from those for which the way counts.

Watch: The contrast between the first two videos is the whole point: the same two places, different paths.
- [Gravity: the path doesn't matter](https://www.youtube.com/watch?v=fLuyZ7ayDog) (6 min)
- [Friction: the path matters](https://www.youtube.com/watch?v=0jWwl0bt6aU) (5 min)
- [Conservative forces](https://www.youtube.com/watch?v=nfawe03nvAY) (2 min)
- [Non-conservative forces](https://www.youtube.com/watch?v=OwNr82QgkP8) (2 min)
- [Work and kinetic energy in short](https://www.youtube.com/watch?v=ZBlHexE8m6A) (7 min)

Topics:
- Work that depends only on the ends
- Work that depends on the path
- The test with a closed loop

Read: A few pages on the two kinds of forces. You are now in the next chapter, on potential energy.
- [Course book, 14.2: Conservative and Non-Conservative Forces](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=314)

### Check yourself

Question: You carry a suitcase up to the next floor, once by the stairs and once by a long ramp. Compare the work done by gravity.
Answer: It is the same, −m g h, where h is the height between the floors. Sideways motion doesn't count, because gravity points straight down.

Question: You push a box over the floor in a circle, back to where it was. What work did gravity do, and what work did friction do?
Answer: Gravity did none. Friction did −μ m g times the whole length of the way, since it was against the motion at every step. That the work on a closed way isn't zero shows that friction is not a conservative force.

## Practice: week 7 {#p7}

Part: Week 7: Energy and work

Goal: You can solve with energy what would be long and dull with forces.

Watch: A collision and then a slide: momentum for the first part, work for the second.
- [A collision, then a rough surface](https://www.youtube.com/watch?v=Lpd_TddOSZY) (7 min)

Topics:
- 1. Object sliding down an inclined plane
- 2. Collision and sliding on a rough surface
- 3. A body on a string, on an inclined plane

Read: The first problem leads you step by step, with numbers. The second is a relative of the one in the video: again two blocks stick together and slide over a surface that gets rougher. But here one block is at rest at first, the friction grows in another way, and a spring waits at the end.
- [Problem Set 7](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset7.pdf)

### Check yourself

Question: Problem 1, the object on the slope: how large are the two works and the kinetic energy at the bottom, and how far does it slide on? Take g = 9.8 m/s².
Answer: Friction does about −20 J, gravity +59 J, and so the kinetic energy is about 38 J. It slides about 3.3 m further. Gravity: 4.0 × 9.8 × 3.0 × sin 30° = 58.8 J. Friction: −0.2 × 4.0 × 9.8 × cos 30° × 3.0 ≈ −20.4 J. On the level, 0.3 × 4.0 × 9.8 × d = 38.4 J, so d ≈ 3.3 m.

## Potential energy {#l23}

Part: Week 8: Potential energy

Goal: You can find the potential energy for gravity and for a spring, and you know why its zero is yours to choose.

Watch: Potential energy belongs to a system, not to one body. Listen for this in the second video.
- [What this week is about](https://www.youtube.com/watch?v=EX0uHJbIw68) (1 min)
- [What potential energy is](https://www.youtube.com/watch?v=nCDOa63Jd6M) (10 min)
- [Gravity near the ground](https://www.youtube.com/watch?v=ThZH56PUwNc) (4 min)
- [Choosing the zero](https://www.youtube.com/watch?v=0EMIK-6LUE4) (5 min)
- [A spring](https://www.youtube.com/watch?v=_7JPHNCT1Qo) (5 min)
- [Gravity between two bodies](https://www.youtube.com/watch?v=t2PkbsWjG80) (8 min)

Topics:
- Potential energy as stored work
- The zero is a choice
- Gravity near the ground: m g h
- Spring: ½ k x²
- Two bodies: −G m₁ m₂ / r

Read: Read about changes in potential energy and about its zero point. Stop where mechanical energy begins.
- [Course book, 14.3: Changes in Potential Energies of a System](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=317)

### Check yourself

Question: You lift a book of 2 kg by 3 m. How much does the potential energy change? Does it matter where you put the zero?
Answer: By 2 × 9.8 × 3 ≈ 59 J. The zero doesn't matter, because only the difference between two places has a meaning.

Question: Why is the energy of a spring positive both when it is stretched and when it is pressed together?
Answer: Either way one has to do work on it, and it can give this work back. In ½ k x² the square takes care of the sign of x.

Question: The potential energy of two bodies that attract each other is −G m₁ m₂ / r. Why is it negative?
Answer: Because its zero was chosen for bodies that are infinitely far apart. To pull them apart one has to do work, that is, add energy until it is zero. So before that it was below zero.

## When energy stays the same {#l24}

Part: Week 8: Potential energy

Goal: You can compare two moments with the help of energy, without knowing what happened in between.

Watch: As with momentum, two pictures help: one for each moment, with its speed and its height.
- [Mechanical energy](https://www.youtube.com/watch?v=z5JfWSocZUQ) (6 min)
- [Pictures of two states](https://www.youtube.com/watch?v=huPKjd3wLyc) (6 min)
- [Worked example: down a round slope](https://www.youtube.com/watch?v=NCCzjtqZ28M) (7 min)
- [Energy and the second law](https://www.youtube.com/watch?v=1UdGbyj8924) (5 min)

Topics:
- Mechanical energy
- When it is conserved
- Two states, one equation
- What energy can't tell

Read: Two pages on mechanical energy. The worked examples at the end of the chapter are good practice.
- [Course book, 14.5: Mechanical Energy and Conservation of Mechanical Energy](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=325)

### Check yourself

Question: A pendulum is let go from a height h above its lowest point. How fast is it at the bottom?
Answer: v = √(2 g h). The tension of the string is at a right angle to the motion and does no work, so m g h turns into ½ m v². Neither the mass nor the length of the string matters.

Question: A small block slides from the rim of a smooth round bowl of radius R. How strongly does it press on the bowl at the lowest point?
Hint: Energy gives you the speed. For the force you need the second law.
Answer: With three times its weight. Energy gives v² = 2 g R. At the bottom, N − m g = m v² / R = 2 m g, so N = 3 m g.

Question: With friction, mechanical energy gets less. Is energy lost?
Answer: No. It has become thermal energy: the block and the surface are a little warmer. The total is still the same, but this part doesn't come back as motion by itself.

## Reading an energy diagram {#l25}

Part: Week 8: Potential energy

Goal: From a graph of the potential energy you can tell where something can go, where it is fast, and where it can rest.

Watch: Imagine a marble on the curve as if it were a hill. This picture is almost always right.
- [Force as a slope](https://www.youtube.com/watch?v=EHCACV8rdig) (4 min)
- [Places to rest, stable or not](https://www.youtube.com/watch?v=DYi8KTt8688) (7 min)
- [Reading the diagram](https://www.youtube.com/watch?v=cwO5KdgBQh0) (5 min)

Topics:
- Force: the slope of the potential energy, with a minus sign
- Stable and unstable places
- Turning points

Read: The energy diagram of a spring, a few pages.
- [Course book, 14.6: Spring Force Energy Diagram](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=326)

### Check yourself

Question: At some place, the potential energy U rises towards larger x. Which way does the force point?
Answer: Towards smaller x, since F = −dU/dx. The force always points "downhill".

Question: What is the difference between a place where U is smallest and one where it is largest?
Answer: At both, the force is zero, so a thing can rest there. At the lowest point, a small push is followed by a force that brings it back: this is stable. At the highest point, the force drives it farther away: this is unstable.

Question: Something moves with the total energy E. What happens where U(x) = E?
Answer: It turns round. There the kinetic energy is zero. Beyond this place, U would be larger than E, and the kinetic energy would have to be negative, which is impossible.

## Practice: week 8 {#p8}

Part: Week 8: Potential energy

Goal: You can combine energy with forces on a circle, the most common pair in exams.

Topics:
- 1. Spring and loop-the-loop
- 2. Slingshot
- 3. Objects on a ring
- 4. Orbital collisions
- 5. Exponential potential energy diagram

Read: Start with the loop. In problems 1 and 2, energy goes with speed, and the second law along the radius goes with force. In problem 3, use energy before and after the collision, but momentum for the collision itself.
- [Problem Set 8](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset8.pdf)

### Check yourself

Question: Problem 1, the loop: how far was the spring pressed together?
Answer: x = √(7 m g R / k). At the top, gravity and the loop push the same way: m g + 2 m g = m v² / R, so v² = 3 g R. The spring had to supply this kinetic energy and the height 2R: ½ k x² = 1.5 m g R + 2 m g R = 3.5 m g R.

## Kinds of collisions {#l26}

Part: Week 9: Collisions

Goal: You can tell elastic from inelastic collisions, and find how much kinetic energy is lost when two bodies stick together.

Watch: Momentum is conserved in all of these. Kinetic energy is only in some.
- [What this week is about](https://www.youtube.com/watch?v=MoRip5VVdkI) (2 min)
- [Momentum in collisions](https://www.youtube.com/watch?v=YLDRzy8Dcgo) (4 min)
- [Kinetic energy in collisions](https://www.youtube.com/watch?v=4ZnijNan49U) (5 min)
- [When things stick together](https://www.youtube.com/watch?v=CcJoqITNvh0) (5 min)

Topics:
- Elastic and inelastic
- Sticking together
- Where the kinetic energy goes

Read: Just the short part that sorts collisions into kinds.
- [Course book, 15.3: Characterizing Collisions](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=375)

### Check yourself

Question: A car of 1000 kg going 20 m/s runs into a car of the same mass that stands still. They stick together. How fast are they, and what part of the kinetic energy is lost?
Answer: 10 m/s, and half of it. Momentum: 1000 × 20 = 2000 × v. The kinetic energy was 200 kJ and is 100 kJ afterwards. The rest went into bending metal, noise and heat.

Question: Can a collision take away all of the kinetic energy?
Answer: Only if the total momentum is zero, as when two equal lumps of clay meet head-on with the same speed and stick. If there is any momentum, something still has to move afterwards, and so some kinetic energy remains.

## Elastic collisions {#l27}

Part: Week 9: Collisions

Goal: You can solve an elastic collision along a line with two simple equations, and set up one in a plane.

Watch: The third video gives the trick that saves the algebra: in an elastic collision along a line, the relative velocity just changes its sign.
- [Worked example: along a line](https://www.youtube.com/watch?v=6-7BOpZ2k04) (11 min)
- [Relative velocity](https://www.youtube.com/watch?v=B6a9FaYI730) (4 min)
- [The equation that saves work](https://www.youtube.com/watch?v=ayIgWaBE0aw) (7 min)
- [The same example again, faster](https://www.youtube.com/watch?v=yA203Lrd39E) (5 min)
- [Worked example: a slingshot in space](https://www.youtube.com/watch?v=1s6_4qX-u2o) (5 min)
- [Collisions in a plane](https://www.youtube.com/watch?v=UE-O9TiKOw0) (7 min)

Topics:
- Momentum and kinetic energy together
- The relative velocity changes its sign
- The slingshot
- Two dimensions

Read: The first is on collisions along a line, the second on collisions in a plane. Leave out everything on the center-of-mass frame for now.
- [Course book, 15.4: One-Dimensional Collisions Between Two Objects](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=375)
- [Course book, 15.6: Two Dimensional Elastic Collisions](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=385)

### Check yourself

Question: Two balls of the same mass collide head-on and elastically. One had been at rest. What happens?
Answer: They swap: the first stops, and the second moves on with its velocity. This is the only way to keep both the momentum and the kinetic energy, other than missing each other.

Question: Two carts move towards each other along a line, at 5 m/s and 1 m/s, and collide elastically. How fast do they move apart?
Answer: At 6 m/s, whatever their masses are. They came together at 5 + 1 = 6 m/s, and in an elastic collision along a line the relative speed is the same after as before.

Question: A billiard ball hits another one at rest, not quite head-on. At what angle do they part, if the collision is elastic and we ignore spin?
Answer: At a right angle. With equal masses, momentum says that the first velocity is the sum of the two new ones, and energy says that its square is the sum of their squares. By Pythagoras, the new velocities are the short sides of a right triangle.

## Practice: week 9 {#p9}

Part: Week 9: Collisions

Goal: You can choose the frame in which a collision is simple.

Topics:
- 1. Ping-pong ball and bowling ball collision
- 2. Satellite fly-by
- 3. Block sliding up a curved surface
- 4. Motion of blocks with a spring
- 5. Collision of a bullet with a spring
- 6. Elastic collision in a plane

Read: Do problems 1 and 2 together, since both need the same idea: sit on the heavy body. But mind the directions. The bowling ball comes towards the ping-pong ball, while the Earth moves away from the satellite that is catching up with it. Then try 3 or 5.
- [Problem Set 9](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset9.pdf)

### Check yourself

Question: Problem 1, the ping-pong ball: what is its velocity after the collision?
Hint: Sit on the bowling ball. What do you see?
Answer: −(v_p + 2 v_b), where v_p and v_b are the two speeds before the collision. Seen from the bowling ball, the ping-pong ball arrives with v_p + v_b and leaves with the same speed the other way. Seen from the ground, the speed v_b of the bowling ball has to be added once more.

## Rigid bodies {#l28}

Part: Week 10: Rotation

Goal: You can describe the motion of a solid thing as that of its center of mass and a rotation about it.

Watch: From here on, things have a size. Much of what you know comes back with new letters: angle for position, ω for velocity, α for acceleration.
- [What this week is about](https://www.youtube.com/watch?v=efH7pq9YVQw) (3 min)
- [What a rigid body is](https://www.youtube.com/watch?v=u_LAfG5uIpY) (3 min)
- [Moving along and turning](https://www.youtube.com/watch?v=ZApVXJZF7pE) (3 min)
- [Angular velocity and acceleration again](https://www.youtube.com/watch?v=2oK7Eb0YZ9U) (3 min)

Topics:
- Rigid bodies
- Moving along and turning
- One angular velocity for all points

Read: Read about rotation around a fixed axis. Stop where kinetic energy begins.
- [Course book, 16.2: Fixed Axis Rotation: Rotational Kinematics](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=399)

### Check yourself

Question: You throw a book so that it tumbles through the air. What is simple in its motion?
Answer: Its center of mass follows the parabola of a thrown ball, if the air doesn't matter. The book turns about this point at the same time. The two can be treated one after the other.

Question: Two points on a turning disk are at the distances r and 2r from the axis. Compare their angular velocities, their speeds, and their accelerations towards the axis.
Answer: The angular velocity is the same for both. The speed r ω is twice as large for the outer point, and so is the acceleration r ω².

## Moment of inertia {#l29}

Part: Week 10: Rotation

Goal: You can find the moment of inertia of simple bodies, and shift it to another axis.

Watch: These are the small pieces of week 4 again. The last two videos go deeper, and can be left out without harm.
- [The kinetic energy of rotation](https://www.youtube.com/watch?v=0QF_uCgZW4Y) (6 min)
- [A rod](https://www.youtube.com/watch?v=1AJbVRQTZlA) (4 min)
- [A disk](https://www.youtube.com/watch?v=BPnbq6BobdA) (6 min)
- [Shifting the axis](https://www.youtube.com/watch?v=r2Qb0vsxa8Y) (4 min)
- [Deeper: a sphere](https://www.youtube.com/watch?v=QmCQUBSsKwQ) (6 min)
- [Deeper: why the axis can be shifted](https://www.youtube.com/watch?v=cMu0hsvgkGk) (6 min)

Topics:
- Kinetic energy: ½ I ω²
- Mass far from the axis counts more
- Rod, disk and hoop
- The parallel axis theorem

Read: Read about kinetic energy and moments of inertia, with the rod and the disk as examples.
- [Course book, 16.3: Rotational Kinetic Energy and Moment of Inertia](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=404)

### Check yourself

Question: A hoop and a solid disk have the same mass and the same radius. Which is harder to set spinning about its center?
Answer: The hoop. All its mass is at the distance R, so I = M R². In the disk, much of the mass is nearer to the axis, and I = ½ M R².

Question: The moment of inertia of a rod about its center is M L² / 12. What is it about one end?
Answer: M L² / 3. The parallel axis theorem adds M times the square of the shift: M L² / 12 + M (L/2)² = M L² / 12 + 3 M L² / 12.

Question: A wheel with I = 0.5 kg m² turns at 10 rad/s. How much kinetic energy does it have?
Answer: ½ × 0.5 × 10² = 25 J.

## Torque {#l30}

Part: Week 10: Rotation

Goal: You can find the torque of a force about a point, with its direction.

Watch: The two videos on the cross product are mathematics. Practice the right-hand rule with your own hand, even if it looks silly.
- [From force to torque](https://www.youtube.com/watch?v=X9K8LT7SCZ0) (10 min)
- [The cross product](https://www.youtube.com/watch?v=9yFkrh7-igc) (5 min)
- [The cross product with components](https://www.youtube.com/watch?v=jM-JYT2j6Yw) (8 min)
- [Torque](https://www.youtube.com/watch?v=1BU28txGAFI) (2 min)
- [The torque of gravity](https://www.youtube.com/watch?v=ByTlCmDoEnk) (5 min)

Topics:
- Torque: distance × force × sine of the angle
- The cross product and the right hand
- About which point?
- Gravity acts at the center of mass

Read: The first is on the cross product; leave out cylindrical coordinates. The second is on torque.
- [Course book, 17.2: Vector Product (Cross Product)](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=421)
- [Course book, 17.3: Torque](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=428)

### Check yourself

Question: You push a door with 20 N, at a right angle, 0.8 m from the hinges. How large is the torque? And if you push along the door, towards the hinges?
Answer: 0.8 m × 20 N = 16 N m in the first case, and zero in the second. Only the part of the force at a right angle to the line from the hinges turns the door.

Question: What is i × j? And j × i?
Answer: i × j = k, and j × i = −k. The order matters in a cross product, unlike in the ordinary one.

Question: A child of 30 kg sits 2 m from the middle of a seesaw. Where must one of 40 kg sit on the other side, so that it balances?
Answer: 1.5 m from the middle. The torques have to be the same: 30 × 2 = 40 × 1.5. The factor g is on both sides and cancels.

## Torque makes things turn faster {#l31}

Part: Week 10: Rotation

Goal: You can use torque = I α, and combine it with the second law for the things that hang on a pulley.

Watch: The worked examples are the pulleys of week 4, but now the pulley has a mass. The last video uses energy instead, for one block on a table without friction and one that hangs. Try that one with forces and torque too, and compare.
- [Torque and angular acceleration](https://www.youtube.com/watch?v=O_M8asN10oQ) (9 min)
- [Torques inside a body cancel](https://www.youtube.com/watch?v=PKOhhK7kPi4) (3 min)
- [Worked example: measuring a moment of inertia](https://www.youtube.com/watch?v=reUjl788R9Q) (7 min)
- [Worked example: two weights on a real pulley](https://www.youtube.com/watch?v=FlHKTvUjD6g) (11 min)
- [Pulleys with a mass](https://www.youtube.com/watch?v=uRUAnKCyyig) (4 min)
- [Worked example: two blocks and a pulley, with energy](https://www.youtube.com/watch?v=2guwjwIHmGg) (8 min)

Topics:
- Torque = moment of inertia × angular acceleration
- A pulley with a mass has two tensions
- The rope as the link between a and α

Read: Read about torque and angular acceleration, with the examples.
- [Course book, 17.4: Torque, Angular Acceleration, and Moment of Inertia](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=434)

### Check yourself

Question: A hoop and a disk with the same mass and radius are turned by the same torque. Compare their angular accelerations.
Answer: The disk's is twice as large, because its moment of inertia is only half as large.

Question: Why is the tension on the two sides of a pulley not the same, once the pulley has a mass?
Answer: Because the pulley needs a torque to turn faster, and only the difference of the tensions can supply it: (T₂ − T₁) R = I α. If I is zero, or if nothing accelerates, the tensions are equal again.

Question: A rope is wound around a solid disk with the mass M that can turn freely. A weight with the mass m hangs on the rope and falls. What is its acceleration?
Answer: a = m g / (m + ½ M). For the weight, m g − T = m a. For the disk, T R = ½ M R² × a / R, so T = ½ M a. Check it: with M = 0 the weight falls freely, and with a huge M it hardly moves.

## Practice: week 10 {#p10}

Part: Week 10: Rotation

Goal: You can treat a system in which some things slide and others turn.

Watch: One longer problem with everything in it: blocks, friction, and a pulley with a mass.
- [Blocks, friction and a massive pulley](https://www.youtube.com/watch?v=IWD-Aue6aIk) (16 min)

Topics:
- 1. Moment of inertia: disc and washer
- 2. Compound pulley
- 3. Suspended rod
- 4. Person standing on a hill
- 5. A cylinder in a V-groove
- 6. A massive pulley and a block on an incline

Read: Problem 1 is a good beginning, and problem 6 is close to the video. The person on the hill needs no motion at all, only forces and torques that cancel.
- [Problem Set 10](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset10.pdf)

### Check yourself

Question: Problem 1, the disc and the washer: what are the three moments of inertia?
Hint: Take the washer as a large disc from which a small one is missing.
Answer: ½ M R² about the center of the disc, and 3/2 M R² about a point on its rim. For the washer it is about 4.4 × 10⁻⁵ kg m². From density × π r² × thickness, the large disc would have 0.0942 kg and the missing one 0.0179 kg. So I = ½ × 0.0942 × 0.031² − ½ × 0.0179 × 0.0135². Books write the same as ½ m (r_o² + r_i²), where m ≈ 0.076 kg is the mass of the washer itself.

## Angular momentum of a point {#l32}

Part: Week 11: Angular momentum

Goal: You can find the angular momentum of a moving point, and know that it depends on the point you measure from.

Watch: The surprise in this lesson is that something can have angular momentum without going round in a circle.
- [What this week is about](https://www.youtube.com/watch?v=6h3T3qIkxqw) (2 min)
- [Angular momentum of a point](https://www.youtube.com/watch?v=Idx3VgOpUDk) (3 min)
- [How to calculate it](https://www.youtube.com/watch?v=WwvDJqtHNBU) (3 min)
- [Worked example: about different points](https://www.youtube.com/watch?v=d2POYCmmM8A) (6 min)
- [Motion in a circle](https://www.youtube.com/watch?v=2tSUT6HDeaw) (3 min)

Topics:
- Angular momentum: r × p
- It depends on the point one chooses
- On a circle: m r² ω

Read: Read about the angular momentum of one particle, and how torque changes it.
- [Course book, 19.2: Angular Momentum about a Point for a Particle](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=469)

### Check yourself

Question: A car drives along a straight road at a steady speed. You stand 10 m beside the road. Does the car have angular momentum about you? Does it change?
Answer: It has, and it stays the same: m v × 10 m. What counts is the distance between you and the line on which the car moves, not the distance to the car. No torque acts, so nothing changes.

Question: What is the angular momentum of the same car about a point on the road ahead of it?
Answer: Zero, because its line of motion goes through that point. Angular momentum has no meaning until you have said about which point.

## Angular momentum of a body {#l33}

Part: Week 11: Angular momentum

Goal: You can use L = I ω for a symmetric body, and know when it holds.

Watch: The first video shows why symmetry matters: with two masses opposite each other, the awkward parts cancel.
- [Worked example: two points going round](https://www.youtube.com/watch?v=mHVnpuhfpvI) (7 min)
- [A symmetric body](https://www.youtube.com/watch?v=rd9d0WBFzt8) (4 min)
- [When the point you choose doesn't matter](https://www.youtube.com/watch?v=tO6Wh_HhifI) (6 min)
- [Kinetic energy and angular momentum](https://www.youtube.com/watch?v=NbXDgm7UyVM) (3 min)

Topics:
- L = I ω
- Why symmetry matters
- Kinetic energy: L² / (2I)

Read: Read about systems of particles and rotation about a fixed axis.
- [Course book, 19.6: Angular Momentum of a System of Particles](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=479)

### Check yourself

Question: A disk turns at 4 rad/s and has a moment of inertia of 0.5 kg m². What are its angular momentum and its kinetic energy?
Answer: L = I ω = 2 kg m²/s, and the kinetic energy is ½ I ω² = 4 J. The same comes from L² / (2I) = 4 / 1.

Question: Two bodies have the same angular momentum. One has twice the moment of inertia of the other. Which has more kinetic energy?
Answer: The one with the smaller moment of inertia, twice as much. The energy is L² / (2I), so with the same L, a smaller I means more energy.

Question: When is the angular momentum of a system the same about every point?
Answer: When its total momentum is zero, for example for a wheel that spins in one place.

## When angular momentum stays the same {#l34}

Part: Week 11: Angular momentum

Goal: You can tell when angular momentum is conserved, and use it for collisions in which something begins to turn.

Watch: In the last video, momentum is not conserved, because the pivot pushes. Angular momentum about the pivot is. Choosing this point is the whole trick.
- [Torque and angular momentum: a point](https://www.youtube.com/watch?v=DSk8HTcB7x0) (3 min)
- [Torque and angular momentum: a system](https://www.youtube.com/watch?v=x5WavAj2M8A) (4 min)
- [Angular impulse](https://www.youtube.com/watch?v=W3TqFzVh_rE) (4 min)
- [Demonstration: a bicycle wheel](https://www.youtube.com/watch?v=3JzsqGZ6opI) (1 min)
- [Worked example: a particle hits a ring](https://www.youtube.com/watch?v=c15RtHXBVuQ) (8 min)

Topics:
- Torque changes angular momentum
- No torque, no change
- Choosing the point wisely
- Angular impulse

Read: Read about conservation of angular momentum, with its example.
- [Course book, 19.8: Principle of Conservation of Angular Momentum](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=487)

### Check yourself

Question: A spinning skater pulls in the arms and halves the moment of inertia. What happens to the angular velocity, and to the kinetic energy?
Answer: Both double. L = I ω stays the same, so ω doubles, and ½ I ω² does too. The extra energy comes from the muscles: pulling the arms in is work.

Question: Somebody sits on a stool that can turn freely, at rest, holding a wheel that spins about an upright axle. They turn the wheel upside down. What happens?
Answer: The person and the stool begin to turn, the way the wheel was spinning at first. The total angular momentum about the upright axis has to stay the same. The wheel's has changed its sign, so the person must take up twice the amount.

Question: A torque of 2 N m acts for 3 s on a wheel with I = 1.5 kg m², which was at rest. How fast does the wheel turn then?
Answer: 4 rad/s. The torque times the time is the change in angular momentum, 6 kg m²/s, and 6 / 1.5 = 4.

## Practice: week 11 {#p11}

Part: Week 11: Angular momentum

Goal: You can find the point about which nothing from outside exerts a torque.

Topics:
- 1. Bug walking on a pivoted ring
- 2. A rigid rod
- 3. Elastic collision between a ball and a pivoted rod
- 4. Elastic collision of an object and a pivoted ring
- 5. A spaceship and a planet

Read: The bug on the ring is the prettiest problem of the course. The spaceship brings together angular momentum and energy.
- [Problem Set 11](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset11.pdf)

### Check yourself

Question: Problem 1, the bug: how fast does the ring turn when the bug is halfway round, and when it is back at the pivot?
Hint: About the pivot, the ring has the moment of inertia 2 m₁ R².
Answer: ω = m₂ v / ((m₁ + 2 m₂) R), against the direction in which the bug walks, and zero at the end. The total angular momentum about the pivot stays zero. Halfway round, the bug is 2R from the pivot, and its speed over the table is v − 2 R ω. So m₂ × 2R × (v − 2 R ω) = 2 m₁ R² ω. Back at the pivot, the bug's distance is zero, so it has no angular momentum, and the ring can't have any either. But the ring has turned.

## Rolling {#l35}

Part: Week 12: Rolling

Goal: You can add moving along and turning for any point of a wheel, and say what "without slipping" means.

Watch: Look at the same wheel first as if you moved along with it, and then from the ground.
- [What this week is about](https://www.youtube.com/watch?v=EhgF2OViDDs) (2 min)
- [A wheel moves and turns](https://www.youtube.com/watch?v=oILq3xz_XtU) (3 min)
- [Seen from its center](https://www.youtube.com/watch?v=WxkwkGEVu-E) (2 min)
- [Seen from the ground](https://www.youtube.com/watch?v=lkeX42KQjac) (2 min)
- [Rolling, slipping and skidding](https://www.youtube.com/watch?v=1UD560RQ684) (6 min)
- [The point that touches the ground](https://www.youtube.com/watch?v=4r1xgrWbALg) (4 min)

Topics:
- Velocity of the center plus velocity from turning
- Without slipping: v = R ω
- The point that touches the ground is at rest

Read: Read about motion that is both, up to rolling without slipping. Two examples are enough.
- [Course book, 20.2: Constrained Motion: Translation and Rotation](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=497)

### Check yourself

Question: A bicycle goes 5 m/s. How fast do the top and the bottom of its wheel move, seen from the ground?
Answer: The top moves at 10 m/s, and the point that touches the ground is at rest for a moment. At the top the velocity of the bicycle and that from the turning add up; at the bottom they cancel.

Question: The brakes lock a car's wheels while it still moves. Compare v and R ω. What about wheels that spin on ice?
Answer: With locked wheels ω = 0, so v is larger than R ω, and the car skids. With wheels spinning on ice, R ω is larger than v. Only when v = R ω do they roll without slipping.

## Forces on a rolling wheel {#l36}

Part: Week 12: Rolling

Goal: You can use the second law and the torque equation on the same body, linked by the condition for rolling.

Watch: Guess the direction of the friction before each video. The spool in the demonstration fools almost everybody.
- [Friction on a rolling wheel](https://www.youtube.com/watch?v=hxa6jAYA980) (4 min)
- [Worked example: down a slope](https://www.youtube.com/watch?v=CfTLS6YYPms) (6 min)
- [Demonstration: a spool](https://www.youtube.com/watch?v=cHKyuSAySyE) (1 min)
- [Worked example: a yo-yo on the floor](https://www.youtube.com/watch?v=TvdmaZR6m8Q) (6 min)
- [The method in short](https://www.youtube.com/watch?v=RX88J2e4W0M) (3 min)

Topics:
- Two equations and one condition
- Static friction at the point of contact
- Which way the friction points

Read: Read how the two equations go together, and then one or two of the worked examples at the end of the chapter.
- [Course book, 21.3: Translational and Rotational Equations of Motion](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=521)

### Check yourself

Question: A disk rolls down a slope without slipping. Which way does the friction point, and what does it do?
Answer: Up the slope. It holds the disk back, so that it gains speed more slowly than it would by sliding without friction, and it gives the torque that makes the disk turn faster. It does no work, because the point that touches the slope is at rest.

Question: What is the acceleration of a solid disk that rolls down a slope with the angle θ?
Answer: a = ⅔ g sin θ. Along the slope, m g sin θ − f = m a. For the turning, f R = ½ m R² × a / R, so f = ½ m a. Together, m g sin θ = 3/2 m a. Without friction it would slide with g sin θ, which is more.

Question: An ideal wheel rolls along level ground at a steady speed, with nothing pulling it. How large is the friction?
Answer: Zero. A friction force would change its speed, and its torque would change the turning. With v = R ω already true, neither is needed. Real wheels slow down for other reasons, such as the tire bending.

## Energy of rolling things {#l37}

Part: Week 12: Rolling

Goal: You can share out the kinetic energy between moving and turning, and predict who wins a race down a slope.

Watch: The second video solves the slope of the last lesson again, in fewer steps.
- [Kinetic energy of both](https://www.youtube.com/watch?v=ZMa-xKcM2L8) (8 min)
- [Worked example: down a slope with energy](https://www.youtube.com/watch?v=xh_LCHvzp-Q) (4 min)
- [Angular momentum of both](https://www.youtube.com/watch?v=V1I-vrXGl3A) (7 min)

Topics:
- ½ m v² + ½ I ω²
- The race down a slope
- Angular momentum: of the center, and about it

Read: Two short parts of two chapters: the kinetic energy of a body that moves and turns, and how work changes it.
- [Course book, 20.4: Kinetic Energy of a System of Particles](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=513)
- [Course book, 21.5: Work-Energy Theorem](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=527)

### Check yourself

Question: A solid sphere, a solid disk and a hoop roll down the same slope. In which order do they arrive? Do their masses and sizes matter?
Answer: The sphere first, then the disk, then the hoop. The more of the energy goes into turning, the less is left for moving. Only the shape matters, that is, the number c in I = c M R²: 2/5 for the sphere, 1/2 for the disk, 1 for the hoop. Mass and radius cancel.

Question: What part of a rolling disk's kinetic energy is in its turning?
Answer: One third. The part for moving is ½ m v². That for turning is ½ × ½ m R² × (v / R)² = ¼ m v². So it is ¼ of a total of ¾.

Question: How fast is a solid disk after rolling down from the height h?
Answer: v = √(4 g h / 3). From m g h = ¾ m v². Something that slides without friction gets √(2 g h), which is a bit faster.

## Practice: week 12 {#p12}

Part: Week 12: Rolling

Goal: You can put everything from this course to work in one problem.

Topics:
- 1. Bicycle wheel
- 2. Rolling without slipping
- 3. Cubical block collision with a low ridge
- 4. Yo-yo rolling on an inclined plane
- 5. Billiards

Read: Billiards is a worthy last problem: a ball that first skids and then rolls. The bicycle wheel is the easiest.
- [Problem Set 12](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/MIT8_01F16_pset12.pdf)

### Check yourself

Question: Problem 1, the bicycle wheel: where is the bead at the time t?
Answer: x = x₀ + V t + R sin(V t / R), and y = R + R cos(V t / R). The wheel turns with ω = V / R. At t = 0 this gives the top of the wheel, x₀ and 2R. The bead's velocity there is 2V, and it is zero whenever the bead touches the ground, as it should be.

## Why a gyroscope doesn't fall {#l38}

Part: If you want more

Goal: You can explain with torque and angular momentum why a spinning wheel, held at one end of its axle, moves sideways and doesn't fall.

Watch: Three longer videos, more difficult than the rest and not needed for anything else. They are here because this is one of the most beautiful things in mechanics.
- [Forces, torque and turning](https://www.youtube.com/watch?v=ThP6wQkf5ec) (17 min)
- [How fast the axle goes round](https://www.youtube.com/watch?v=jOPA3XY-V3U) (14 min)
- [The nodding of the axle](https://www.youtube.com/watch?v=5oLLnCGStUc) (13 min)

Topics:
- The torque of gravity is horizontal
- The angular momentum changes its direction
- The faster the spin, the slower the axle goes round

Read: The pages on the gyroscope, with drawings.
- [Course book, 22.2: Gyroscope](https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/mit801sc_f16_coursetextbook.pdf#page=552)

### Check yourself

Question: The axle of a spinning wheel is held up at one end. Gravity pulls the wheel down. Why does the axle move sideways?
Answer: The torque of gravity about the support is horizontal, and at a right angle to the axle. The angular momentum along the axle must change in the direction of the torque, so it turns sideways instead of tipping down. Without the spin there would be no angular momentum to turn, and the wheel would simply fall.

Question: The wheel slowly loses its spin. Does the axle go round faster or slower?
Answer: Faster. The angular velocity of the axle is about M g d / (I ω), where ω is the spin and d the distance from the support to the wheel. With less spin, the same torque turns the angular momentum more quickly.
