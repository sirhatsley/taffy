# Changing the tutorial

What the tutorial says and does is a list, in [crates/studio-app/src/tutorial/first_drawing.rs](crates/studio-app/src/tutorial/first_drawing.rs). The card, the pink line and the buttons are in `tutorial.rs` beside it, which rarely has to change.

## A step

```rust
Step {
    title: "Fill it",
    text: "Press `G` for the fill tool.\n\nClick inside your outline.",
    at: Spot::Named("tool color"),
    panels: &[],
    done: Done::When(|now| !now.nodes().is_empty()),
},
```

| Part | What it is |
|---|---|
| `title` | The heading, which is also in the list of steps |
| `text` | What to do. Backticks go around keys and the names of buttons, and `\n\n` starts a paragraph. At most 520 characters |
| `at` | Where the pink line goes: around a panel, around something with a name, or nowhere |
| `panels` | Panels that open when the step begins. The user can close them again |
| `done` | `Done::Read`, or what has to be true. `now.scene` is the scene, and `now.before` the one from when the step began |

**To change, move or remove a step,** edit the list. The numbers follow. Keep `done` about the result and not about the way there, since most things can be done in several ways.

**To point at something new,** call `tutorial::mark(ui, "its name", rect)` where it is drawn, and use `Spot::Named("its name")`.

**To add another lesson,** make a file like `first_drawing.rs` and add it to `LESSONS`. It shows up in the Help menu. The start screen offers the first one.

## Checking it

`cargo test -p studio-app tutorial` does what each step asks for, and checks that the step notices it, and not before. If a change to the program breaks a step, that test names it. A new step needs a line there, in `every_step_is_done_by_what_it_asks_for_and_by_nothing_before`.

The test can't tell whether the words are still right. When a button or a menu that the tutorial mentions gets another name, search the text for the old one, and go through the steps once in the program.
