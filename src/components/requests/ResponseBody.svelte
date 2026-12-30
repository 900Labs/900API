<script lang="ts">
  import { onDestroy } from 'svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { responseBoundaries, searchResponse } from '../../lib/responseSearch'

  let { text, query, count = $bindable(0) }: { text: string; query: string; count: number } = $props()
  let starts = $derived(responseBoundaries(text))
  let chunks = $derived(starts.slice(0, -1).map((start, i) => {
    const end = starts[i + 1]
    const body = text.slice(start, end)
    // Only whole lines can be laid out independently. Preserve wrapping for
    // raw, single-line bodies even when they span many chunks.
    let lines = 0
    if ((start === 0 || text[start - 1] === '\n') && (end === text.length || text[end - 1] === '\n')) {
      for (let pos = 0; pos < body.length; ) {
        lines++
        const newline = body.indexOf('\n', pos)
        if (newline < 0) break
        pos = newline + 1
      }
    }
    return { body, lines }
  }))
  let search = $derived(searchResponse(text, query, starts))
  $effect(() => { count = search.count })

  const visible = new SvelteSet<number>([0])
  const observer = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver(entries => {
    for (const entry of entries) {
      const index = Number((entry.target as HTMLElement).dataset.chunk)
      if (entry.isIntersecting) visible.add(index)
      else visible.delete(index)
    }
  })
  onDestroy(() => observer?.disconnect())

  function observe(node: HTMLElement, index: number) {
    observer?.observe(node)
    return {
      destroy() {
        observer?.unobserve(node)
        visible.delete(index)
      }
    }
  }
</script>

{#snippet highlighted(body: string, index: number)}
  {@const matches = search.ranges(index)}
  {#each matches as match, i}
    {@const before = body.slice(matches[i - 1]?.end ?? 0, match.start)}
    {before}<span class="rounded bg-warning/30 text-warning" data-highlight>{body.slice(match.start, match.end)}</span>
  {/each}{body.slice(matches.at(-1)?.end ?? 0)}
{/snippet}

<!-- Keep adjacent chunks flush. Whitespace between spans is response text in a pre. -->
<pre class="whitespace-pre-wrap font-mono text-sm">{#each chunks as chunk, index (index)}<span
  data-chunk={index} use:observe={index} class:lines={chunk.lines > 0} style:--lines={chunk.lines}
>{#if search.count && (!observer || visible.has(index))}{@render highlighted(chunk.body, index)}{:else}{chunk.body}{/if}</span>{/each}</pre>

<style>
  .lines {
    display: block;
    content-visibility: auto;
    contain-intrinsic-block-size: auto calc(var(--lines) * 1lh);
  }
</style>
