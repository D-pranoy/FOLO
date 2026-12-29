<!-- The invites that can still be used, without their codes, each to be cancelled. -->
<script lang="ts">
  import type { components } from "../api/schema";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Row from "../components/Row.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";

  interface Props {
    session: Session;
    /** The invite just made: the list is read again when it changes. */
    made: string | undefined;
    oncancelled: (id: string) => void;
  }

  let { session, made, oncancelled }: Props = $props();

  let invites = $state.raw<readonly components["schemas"]["InviteInfo"][]>([]);
  let failed = $state("");
  let asked = 0;

  async function read(): Promise<void> {
    const mine = ++asked;
    try {
      const answer = await session.client.get("/sources/invites");
      if (mine !== asked) return;
      invites = answer;
      failed = "";
    } catch (cause) {
      if (mine === asked) failed = (cause as Error).message;
    }
  }

  $effect(() => {
    // Read on opening, and again for a new invite
    void made;
    void read();
  });

  async function cancel(id: string): Promise<void> {
    try {
      await session.client.delete("/sources/invites/{id}", { path: { id } });
      oncancelled(id);
    } catch (cause) {
      toast(`Couldn't cancel the invite: ${(cause as Error).message}`);
    }
    // Also after a failure: it may have been used up or have run out
    await read();
  }
</script>

{#if invites.length}
  <h3 class="section-label">Open invites</h3>
  {#each invites as invite, i (invite.id)}
    <Row>
      <span class="grow">
        Invite {i + 1}: {invite.uses} use{invite.uses === 1 ? "" : "s"} left, until {new Date(
          invite.expires * 1000,
        ).toLocaleString()}
      </span>
      <ConfirmButton
        label="Cancel invite"
        confirm="Cancel it?"
        about={String(i + 1)}
        onconfirm={() => void cancel(invite.id)}
      />
    </Row>
  {/each}
{/if}
{#if failed}<p class="note" role="alert">Couldn't list the open invites: {failed}</p>{/if}

<style>
  .grow {
    flex: 1;
    min-width: 0;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
