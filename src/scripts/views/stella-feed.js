// A stream event only invalidates the live rows. Explicit history refreshes
// (send, completion, server snapshots) include any pending deltas immediately.
export function createFeedPainter(feed, paint) {
  let frame = null;
  function update(history = true) {
    if (frame !== null) cancelAnimationFrame(frame);
    frame = null;
    const follow = !feed.childElementCount || feed.scrollHeight - feed.clientHeight - feed.scrollTop <= 40;
    paint(history);
    if (follow) feed.scrollTop = feed.scrollHeight;
  }
  function schedule() {
    if (frame !== null) return;
    frame = requestAnimationFrame(() => {
      frame = null;
      if (feed.isConnected) update(false);
    });
  }
  return {update, schedule};
}

// History snapshots contain fresh objects. Match the rendered inputs by
// position (also the copy/edit index), preserving untouched rows and controls.
// Each row renderer returns one element. Parse all changed rows in one pass.
export function createFeedHistory(feed) {
  const rows = [];
  return function sync(keys, render, before = null) {
    while (rows.length > keys.length) rows.pop().node.remove();
    const changed = [];
    for (let i = 0; i < keys.length; ++i) {
      if (rows[i]?.key !== keys[i]) changed.push(i);
    }
    if (!changed.length) return [];
    const template = document.createElement("template");
    template.innerHTML = changed.map(i => render(i).trim()).join("");
    const nodes = [...template.content.children];
    changed.forEach((i, j) => {
      const node = nodes[j];
      if (rows[i]) rows[i].node.replaceWith(node);
      rows[i] = {key: keys[i], node};
    });
    feed.insertBefore(template.content, before);
    return nodes;
  };
}
