<script lang="ts">
  // Registrazioni salvate sul 6022BE remoto: scarica sul computer o elimina.
  import { deleteRecording, downloadRecording, remoteRecordings } from '../api'
  import type { RemoteRecording } from '../types'
  import { tr } from '../i18n/msg/shell'
  import { getLocale } from '../i18n/i18n.svelte'
  import { formatBytes } from './controls/file'

  interface Props {
    onclose: () => void
  }

  let { onclose }: Props = $props()

  let items = $state<RemoteRecording[]>([])
  let loading = $state(true)
  let busy = $state<string | null>(null)
  let error = $state<string | null>(null)
  let notice = $state<string | null>(null)
  // Conferma in due clic: la webview di Tauri non mostra window.confirm().
  let armed = $state<string | null>(null)

  async function reload() {
    loading = true
    try {
      items = await remoteRecordings()
    } catch (err) {
      error = String(err)
    } finally {
      loading = false
    }
  }

  async function download(item: RemoteRecording) {
    busy = item.name
    error = null
    notice = null
    try {
      const path = await downloadRecording(item.name)
      notice = tr('recordingsSaved', { percorso: path })
    } catch (err) {
      error = String(err)
    } finally {
      busy = null
    }
  }

  async function remove(item: RemoteRecording) {
    if (armed !== item.name) {
      armed = item.name
      error = null
      notice = tr('recordingsDeleteConfirm', { nome: item.name })
      return
    }
    armed = null
    busy = item.name
    error = null
    notice = null
    try {
      await deleteRecording(item.name)
      await reload()
    } catch (err) {
      error = String(err)
    } finally {
      busy = null
    }
  }

  function date(seconds: number): string {
    return new Date(seconds * 1000).toLocaleString(getLocale())
  }

  reload()
</script>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape') onclose() }} />

<div
  role="presentation"
  onclick={(event) => { if (event.target === event.currentTarget) onclose() }}
  style="position:fixed;inset:0;z-index:60;background:#05070ad9;display:flex;align-items:center;justify-content:center;padding:20px"
>
  <div class="card" role="dialog" aria-modal="true" aria-label={tr('recordingsTitle')} style="width:min(720px,100%);max-height:100%;overflow:auto;display:flex;flex-direction:column;gap:14px;padding:16px 18px;background:#0e1115;border-color:#3a4350;box-shadow:0 20px 60px #000c">
    <div style="display:flex;align-items:flex-start;gap:12px">
      <h2 style="flex:1;font-size:18px;font-weight:700">{tr('recordingsTitle')}</h2>
      <button class="btn" type="button" onclick={onclose} aria-label={tr('recordingsClose')} style="height:34px;padding:0 10px">
        <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M2 2l10 10M12 2 2 12"></path></svg>
        <span class="kbd">Esc</span>
      </button>
    </div>

    {#if error}
      <div role="alert" style="font-size:13px;line-height:1.45;color:#ff7a6b;text-wrap:pretty">{error}</div>
    {/if}
    {#if notice}
      <div role="status" class="mono" style="font-size:13px;line-height:1.45;color:#9aa3af;word-break:break-all">{notice}</div>
    {/if}

    {#if loading}
      <div style="font-size:13px;color:#9aa3af">{tr('recordingsLoading')}</div>
    {:else if items.length === 0}
      <div style="font-size:13px;color:#9aa3af">{tr('recordingsEmpty')}</div>
    {:else}
      <table class="recs" style="width:100%;border-collapse:collapse;font-size:13px">
        <thead>
          <tr style="text-align:left;color:#9aa3af;border-bottom:1px solid #232932">
            <th style="padding:6px 8px;font-weight:600">{tr('recordingsName')}</th>
            <th style="padding:6px 8px;font-weight:600">{tr('recordingsSize')}</th>
            <th style="padding:6px 8px;font-weight:600">{tr('recordingsDate')}</th>
            <th style="padding:6px 8px"></th>
          </tr>
        </thead>
        <tbody>
          {#each items as item (item.name)}
            <tr style="border-bottom:1px solid #1b2128">
              <td class="mono name" style="padding:8px;word-break:break-all">{item.name}</td>
              <td class="mono" style="padding:8px;white-space:nowrap;color:#c3cad4">{formatBytes(item.bytes)}</td>
              <td style="padding:8px;white-space:nowrap;color:#c3cad4">{date(item.modified)}</td>
              <td class="actions" style="padding:8px;white-space:nowrap">
                <div style="display:flex;gap:6px;justify-content:flex-end">
                  <button class="btn" disabled={busy !== null} onclick={() => download(item)}>{tr('recordingsDownload')}</button>
                  <button class="btn" disabled={busy !== null} onclick={() => remove(item)}>{armed === item.name ? tr('recordingsDeleteSure') : tr('recordingsDelete')}</button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
</div>

<style>
  /* Schermo stretto (telefono): una scheda per file, nome e pulsanti su righe intere. */
  @media (max-width: 560px) {
    .recs thead {
      display: none;
    }
    .recs tr {
      display: grid;
      grid-template-columns: auto 1fr;
      gap: 4px 12px;
      padding: 10px 0;
    }
    .recs td {
      padding: 0 !important;
    }
    .recs td.name,
    .recs td.actions {
      grid-column: 1 / -1;
    }
    .recs td.actions div {
      justify-content: flex-start !important;
      margin-top: 4px;
    }
  }
</style>
