# ADR-0056: Switching a node's role

Status: Accepted
Date: 2026-12-24

## Context

[ADR-0003](ADR-0003-system-roles.md) D6 says that a controller becomes a source by joining another controller, that its configuration stays dormant, that it asks before handing over its own sources, and that leaving restores the controller role. [Control plane](../architecture/control-plane.md#switching-roles) lists the ways. Building it ([RB-16](../runbooks/m7-network.md#rb-16-source-pairing-and-link) step 7) leaves questions:

- The role takes a restart ([ADR-0034](ADR-0034-the-node-process.md) D7), and nothing restarts a node that a person started, or tells one supervisor from another.
- A source listens on loopback only. A controller that switches first and then finds that the invite has expired is cut off from its LAN clients, with its lights off, and has no controller either.
- A source has one owner and refuses every other controller ([ADR-0040](ADR-0040-pairing-by-invite.md) D6), so its owner can't hand it over yet.
- "The owner releases the source" isn't a message: an unpaired source only finds out by being refused.
- A source that has always been one must not turn into a controller when it is released.
- "Uploads its scenes" doesn't say how, or what the receiving controller has to trust.

Below, **B** is the controller that becomes a source, and **A** the one it joins.

## Decision

### Becoming a source

- **D1.** **Pair first, switch afterwards.** B stays a controller, lights on, while it dials A with the invite. Only when A has answered `ok` does B keep A as its owner, write `role = "source"` to `node.toml`, and start over. When A refuses or can't be reached, nothing has changed.
  - B dials with the invite, and then with `connect` when the invite is refused, as a source does (ADR-0040 D5). The same code works again after a crash that came between A's answer and B's disk.
  - It gives up after 12 s. It doesn't keep trying in the background: a role that changes minutes after the click surprises.
  - While B switches it pairs no source itself, so two controllers that join each other don't both become sources.
  - When B can't write its pairing or its role, it takes back what it wrote and stays a controller. A then lists a source that never links, and the error says so.
- **D2.** **The API:** `POST /system/join` with `{code, become_source: true}`. Without `become_source` a controller still answers `409 not_a_source`, so `folo join` never switches a role by accident. The answer is a `JoinResult`; with `connected` the node starts over right after it.
  - `409 overridden` when a variable or a flag fixes the role, before anything is dialled: the next start would undo the switch.
  - `409 switching` while another switch, a handover or a restore runs.
  - `409 updating` while a new version is being installed or tried out ([ADR-0053](ADR-0053-applying-updates.md)).
  - **Loopback only,** like the rest of `/system/join`. After the switch the node can only be reached at the machine, so the person had better be there. *Provisional: allowing an admin on the LAN is one line, but they lose the node's UI with the click, and only A can give it back.*
- **D3.** **The node starts over within its process:** it stops as it does at its end, which releases its outputs, and starts again from its files, with the flags and variables it had. This works alike under the desktop app, a service manager, Docker and a terminal, and no supervisor sees an exit. It takes the port again for up to 5 s, in case the operating system still holds it. **Nothing of the old start may write after the new one has read:** a switch waits its turn behind a restore, a join request is cancelled, and the node starts over only once no request or task holds it any more. Two writers don't hold it: the configuration waiting to be kept is written or dropped before, and a late consent to capture (D14) is removed once the capture agent has ended. After 30 s the node exits instead, with status 1, and starts in its new role the next time; where nothing starts it again, as in a terminal, it stays off.
  - **A new version that is on trial proves itself first,** and an installer finishes: the next start would take either for a failed update. After Leave or a release the node starts over when that has ended, at most two minutes later for a trial. The old owner has no say meanwhile, in updates either.
- **D4.** **Dormant configuration.** The documents, the library, the provider credentials, the client keys and the master key stay as they are, and nothing uses them. The update policy is the exception: a source forgets it ([ADR-0052](ADR-0052-approving-and-ordering-updates.md) D11), so a node that is a controller again starts with the default, which installs nothing by itself. A source's own state is only in `secrets.json` (`pairing`) and `source-config.json` ([ADR-0051](ADR-0051-managing-a-source.md)).
- **D5.** **The node remembers that it was a controller:** `pairing.was_controller` in `secrets.json`, set by D1 and gone with the pairing.

### Going back

- **D6.** **Leave controller:** `POST /system/leave`, loopback only. The source forgets its owner, the owner's configuration and a waiting invite, writes `role = "controller"` and starts over (204). It works whether or not the owner can be reached, and also for a node that has always been a source. **Leaving wins:** from the click on, the owner isn't obeyed, not over a new link either, and nothing is captured. A handover the owner asked for is given up; a restore that runs is waited for. `409 not_a_source` on a controller, `409 overridden` when a variable or a flag fixes the role; `folo pair reset` is the way then.
- **D7.** **Released by the owner:** `DELETE /sources/{id}` on A first sends `pair.remove {controller_id}` with A's own id, and waits up to 2 s for the answer. Whatever comes, A then unpairs the source as before.
  - The source takes `pair.remove` only from its owner and only with that controller's own id. It answers `{}` and forgets the owner and its configuration.
  - With `was_controller` it becomes a controller again and starts over. Otherwise it stays a source, waiting for another invite.
  - An older source answers `-32601`, and one that isn't linked hears nothing. Both are refused at their next try, as before, and keep the pairing. A refusal alone never changes a role: it also comes from a controller whose documents were restored, and two controllers would then drive the same lights.

### Handing over B's own sources

- **D8.** **B asks first, and hands over before it switches,** while its sources are still linked: `POST /sources/handover {code}` with an invite of A that has a use for each source and one for B. An invite of B's own is `400 bad_invite`. B passes it to each linked source, all at once, and answers with what became of every one: `handed_over`, `offline`, `refused` or `failed`. The person sees this before they go on. Sources that weren't handed over stay B's, and can be paired with A by hand. **Loopback only,** like D2: a source that moved forgets B, so B can't take it back, and a stolen admin key must not be able to give the sources away.
- **D9.** **`pair.with {invite}` hands the source over:** the invite's controller becomes its owner in place of the sender. The contract's message stays as it is. Consumer controllers will need a way of their own to be added (ADR-0051).
- **D10.** **The source moves only when the new owner has it.** It takes `pair.with` only from its owner, over the encrypted link. It dials the new controller for up to 12 s while the old link stays up. When that one has answered `ok`, the source replaces the owner in one write, forgets the old configuration, answers `{}`, and links to the new owner. From the moment the new owner is accepted it takes no configuration from the old one. When anything fails it answers `-32000`, and the old owner stays.
- **D11.** **B keeps a source it handed over without its key,** as a restore does: its name, inputs and surfaces stay in B's dormant configuration, and work again once it is paired with B again.
- **D12.** **What the invite gives away.** Each source of B learns A's invite, and could use its remaining uses until it expires. B should ask for as many uses as needed, valid for 10 minutes, and A's admin can cancel it.

### Scenes

- **D13.** **B offers its scenes as a pack file, and never sends them.** A source has no rights in its controller, and a pack from one would be written into A's library on a source's word. B's UI offers to save the scenes as a `.folopack` before the switch, and an admin installs it on A like any other pack. The export of a show as a pack isn't built yet: a pack with the author `local` can't be installed elsewhere ([ADR-0038](ADR-0038-content-library.md)), so it has to ask for an author name. *Provisional.*

### Consent to capture the screen

- **D14.** **It isn't passed on.** On Linux the portal's restore token stands for a person's consent, given for the controller there was. The node forgets it, in memory and in `secrets.json`, and ends the capture:
  - when the role is switched or the source changes hands (D1, D6, D7, D10), and with `folo pair reset`;
  - when a controller becomes the owner that wasn't it before, by an invite or a join request. This covers a node made a source with a flag or a variable: its first owner doesn't get what was allowed for the node's own captures.
  - The next controller's first capture asks the person again. While the role changes nothing is captured, so no new consent can slip in.
  - A refusal alone, or a new invite of the same controller, keeps it. So does a source that a flag or a variable makes a controller: its captures then stay with this computer's own controller.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Switch first, then join as a source does | One way to join | An expired invite leaves the node without lights and without a UI on the LAN |
| Exit with a status that asks the supervisor to start it again | Simple in the node | Nobody restarts a node in a terminal, and each supervisor needs a rule |
| Change roles without starting over | No gap | Listeners, outputs, engine and links all depend on the role |
| A source that is refused becomes a controller by itself | No message needed | A restored backup on A would start a second controller on the same lights |
| The new controller takes B's sources itself | One step less | It would need a proof that B agrees; B's own link has it already |
| B sends its scenes over the source link | No file | Rights for sources in their controller |

## Consequences

- The client API gets `become_source`, `POST /sources/handover` and `POST /system/leave`, all additions. The source link's messages don't change: sources now answer `pair.with` and `pair.remove`, which were `-32601` before.
- Everything is refused in demo mode, which fixes the role with a flag.
- The dialogs (RB-11) have to say what happens: the lights stop until A drives them, and this node's UI is then at this computer only.
- **To verify:** the switch under the desktop app and in the Windows service, once they exist.
