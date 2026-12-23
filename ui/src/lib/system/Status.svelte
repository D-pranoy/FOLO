<!-- What the node is and how it runs. The full status is for a browser on the node itself. -->
<script lang="ts">
  import { ApiError } from "../api/client";
  import Pill from "../components/Pill.svelte";
  import Row from "../components/Row.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import type { NodeStatus } from "./system";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  // svelte-ignore state_referenced_locally
  const app = session.app;
  let status = $state.raw<NodeStatus | null>(null);
  let remote = $state(false);
  let failed = $state("");
  let restart = $state.raw<readonly string[]>([]);

  async function read(): Promise<void> {
    try {
      status = await session.client.get("/system/status");
      failed = "";
    } catch (cause) {
      remote = cause instanceof ApiError && cause.code === "loopback_only";
      failed = remote ? "" : (cause as Error).message;
    }
  }

  $effect(() => {
    void read();
  });

  async function reload(): Promise<void> {
    try {
      const result = await session.run((client) => client.post("/system/reload", { body: {} }));
      restart = result.restart_required;
      toast(result.applied.length ? `Applied: ${result.applied.join(", ")}` : "Nothing had changed");
      await read();
    } catch (cause) {
      toast(`Couldn't reload: ${(cause as Error).message}`);
    }
  }

  const info = $derived($app.info);
  const system = $derived($app.system);
</script>

{#if info}
  <dl>
    <dt>Name</dt>
    <dd>{info.name}</dd>
    <dt>Version</dt>
    <dd class="mono">{info.version}</dd>
    <dt>Role</dt>
    <dd>{info.role === "controller" ? "Controller" : "Source"}</dd>
    {#if system}
      <dt>Service</dt>
      <dd>
        {#if system.service.installed}
          {system.service.running ? "Installed and running" : "Installed, not running"}
        {:else}
          Not installed
        {/if}
      </dd>
    {/if}
  </dl>
{/if}

{#if status}
  <dl>
    <dt>Listens on</dt>
    <dd class="mono">{status.listen.address}:{status.listen.port}</dd>
    <dt>Settings folder</dt>
    <dd class="mono">{status.home}</dd>
    <dt>Log file</dt>
    <dd class="mono">{status.log}</dd>
    <dt>Paired sources</dt>
    <dd>{status.pairing.sources}</dd>
  </dl>
  {#each Object.entries(status.workers) as [name, worker] (name)}
    <Row>
      <span class="grow">{name}</span>
      {#if worker.restarts}<span class="note">restarted {worker.restarts} times</span>{/if}
      <Pill
        label={worker.state}
        status={worker.state === "running" ? "ok" : worker.state === "failed" ? "err" : "warn"}
      />
    </Row>
  {/each}
  {#each status.providers as provider (provider.id)}
    <Row>
      <span class="grow">{provider.id} <span class="note">{provider.kind}</span></span>
      <Pill
        label={provider.enabled ? provider.state : "off"}
        status={!provider.enabled
          ? "off"
          : provider.state === "connected"
            ? "ok"
            : provider.state === "error"
              ? "err"
              : "warn"}
      />
    </Row>
  {/each}
  <div class="actions">
    <button type="button" class="btn" onclick={() => void read()}>Refresh</button>
    <button type="button" class="btn" onclick={() => void reload()}>Reload settings from disk</button>
  </div>
  {#if restart.length}
    <p class="note" role="status">Restart FOLO to apply: {restart.join(", ")}</p>
  {/if}
{:else if remote}
  <p class="note">Folders, workers and reloading are shown only in a browser on the computer FOLO runs on.</p>
{:else if failed}
  <p class="note" role="alert">Couldn't read the status: {failed}</p>
  <button type="button" class="btn start" onclick={() => void read()}>Try again</button>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px 14px;
    margin: 0;
  }

  dt,
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .grow {
    flex: 1;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .start {
    align-self: flex-start;
  }
</style>
