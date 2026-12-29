# Recover a source

Status: Accepted

For a second computer that can't get back to its controller. First look at [troubleshooting](../guides/troubleshooting.md#a-second-computer-doesnt-come-back): often a new invite is enough.

## Which case is it?

| Case | What to do |
|---|---|
| The controller is the same, but it unpaired this source, or its address changed and the source doesn't find it by itself | [Join again](../guides/second-computer.md#3-join-with-an-invite) with a new invite. A reset isn't needed |
| The controller is gone, or it was set up new | `folo pair reset`, then join the new one |
| The computer should join another controller | Unpair it on the old one while it is connected: it forgets that controller by itself. If it wasn't connected, `folo pair reset`. Then join the new one |
| The computer should be a controller of its own | On its own page, **System → Leave controller** ([how](../guides/second-computer.md#turn-a-controller-into-a-source-and-back)) |

A source has one owner. It refuses an invite from another controller: "this source is paired with another controller, …; `folo pair reset` makes it forget that one".

## Reset the pairing

You need to be at the source, with access to its files. This can't be done over the network.

1. Stop the node on the source.
2. Only a copy can bring the old pairing back. If you may need it again, copy `secrets.json` from the source's data folder to a private place first, and open the copy to check it. It holds secrets: delete it when the source works.
3. Run this with the same `--home` as the node. For a node that runs with `--service`, add `--service`:

   ```
   folo pair reset
   ```

4. Read the answer:

   | Answer | Meaning |
   |---|---|
   | `forgot controller <id>; unpair this source there too, if it still runs` | Done |
   | `forgot the invite that was waiting` | It wasn't paired yet, and now it isn't trying any more |
   | `not paired` | There was nothing to forget |
   | `not paired: no node has run on <folder>` | This is the wrong home folder |
   | `a node runs on <folder>; stop it first` | The node still runs (exit status 3) |

5. If the old controller still runs, unpair the source there: **Sources**, its card, **Unpair**.
6. Start the node again and [join](../guides/second-computer.md#3-join-with-an-invite).

The source keeps its own identity, its settings and its files. A controller that it joins again knows it under the same id.

## If `FOLO_JOIN` is set

A source without an owner uses the invite in this variable at its next start. Remove the variable, or put a new invite in it, before you start the node again.
