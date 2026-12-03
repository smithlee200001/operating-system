// 所有时间比较都使用纳秒整数；仅在绘图、显示百分比或与日期控件交互时转成浮点数。
(() => {
  const $ = (id) => document.getElementById(id);
  const data = JSON.parse($("report-data").textContent);
  const periods = data.periods.map(([a, b, , offset]) => ({
    a: BigInt(a),
    b: BigInt(b),
    offset,
  }));
  const spans = data.spans.map(([a, b, state]) => ({
    a: BigInt(a),
    b: BigInt(b),
    state,
  }));
  const min = periods[0].a,
    max = periods.at(-1).b;
  const states = { locked: "锁屏", unlocked: "非锁屏", unknown: "未知" };
  const second = 1000000000n,
    ms = 1000000n;
  const lower = (a, b) => (a < b ? a : b);
  const upper = (a, b) => (a > b ? a : b);
  const digits = (n) => String(n).padStart(2, "0");
  // 二分查找导出时记录的 UTC 偏移，使夏令时转换和异地打开都保持原查询的当地时间。
  function offsetAt(t) {
    if (t === max) return data.endOffset;
    let lo = 0,
      hi = periods.length - 1;
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2);
      if (periods[mid].b <= t) lo = mid + 1;
      else hi = mid;
    }
    return periods[lo].offset;
  }
  function offsetLabel(s) {
    const n = Math.abs(s);
    return (
      (s < 0 ? "−" : "+") +
      digits(Math.floor(n / 3600)) +
      ":" +
      digits(Math.floor(n / 60) % 60)
    );
  }
  function wallMillis(t) {
    const seconds = (t - (((t % second) + second) % second)) / second;
    return (
      Number(seconds) * 1000 +
      Number((((t % second) + second) % second) / ms) +
      offsetAt(t) * 1000
    );
  }
  function clock(t, detail = false) {
    const iso = new Date(wallMillis(t)).toISOString();
    let hms = iso.slice(11, 19);
    const fraction = String(((t % second) + second) % second)
      .padStart(9, "0")
      .replace(/0+$/, "");
    if (fraction) hms += "." + fraction;
    else if (!detail && hms.endsWith(":00")) hms = hms.slice(0, 5);
    return detail
      ? iso.slice(0, 10) + " " + hms + " " + offsetLabel(offsetAt(t))
      : hms;
  }
  function duration(t) {
    const s = (t + second / 2n) / second;
    return (
      digits(s / 3600n) + ":" + digits((s / 60n) % 60n) + ":" + digits(s % 60n)
    );
  }
  function totals(parts) {
    const sum = { locked: 0n, unlocked: 0n, unknown: 0n };
    for (const { a, b, state } of parts) sum[state] += b - a;
    return sum;
  }
  const percent = (part, whole) => (100 * Number(part)) / Number(whole);

  // 把整个所选区间映射到同一横轴。午夜不会产生新色块，明细和悬停文本使用完整日期。
  function timeline(start, end, parts) {
    const length = end - start;
    let marks = "",
      rows = "";
    for (const p of parts) {
      const label = states[p.state],
        left = clock(p.a, true),
        right = clock(p.b, true);
      const elapsed = duration(p.b - p.a);
      marks += `<rect class="${p.state}" x="${percent(p.a - start, length)}%" width="${percent(p.b - p.a, length)}%" height="100%"><title>${label} · ${left} 至 ${right} · ${elapsed}</title></rect>`;
      rows += `<tr><td>${label}</td><td>${left}</td><td>${right}</td><td>${elapsed}</td></tr>`;
    }
    // 跨天时把当地日期另列一行；夏令时回拨时附上偏移，区分重复的钟点。
    const dateAt = (t) => new Date(wallMillis(t)).toISOString().slice(0, 10);
    const showDate = dateAt(start) !== dateAt(end);
    const showOffset = offsetAt(start) !== offsetAt(end);
    const count = length >= 4n * second && !showOffset ? 4 : 1;
    const ticks = [];
    for (let i = 0; i <= count; i++) {
      let t = start + (length * BigInt(i)) / BigInt(count);
      // 内部刻度按整秒或整分钟对齐，首尾保留用户指定的精确边界。
      if (i > 0 && i < count) {
        const unit = length >= 240n * second ? 60n * second : second;
        t = ((t + unit / 2n) / unit) * unit;
      }
      const date = showDate ? `<small>${dateAt(t)}</small>` : "";
      const offset = showOffset
        ? `<small>UTC${offsetLabel(offsetAt(t))}</small>`
        : "";
      ticks.push(
        `<span style="left:${percent(t - start, length)}%">${date}${clock(t)}${offset}</span>`,
      );
    }
    return `<svg role="img" aria-label="所选区间的连续锁屏状态时间线">${marks}</svg>
      <div class="axis">${ticks.join("")}</div>
      <details><summary>区间明细（${parts.length}）</summary>
      <table><thead><tr><th>状态</th><th>开始</th><th>结束</th><th>时长</th></tr></thead><tbody>${rows}</tbody></table></details>`;
  }
  function render(start, end) {
    const parts = spans
      .filter((p) => p.b > start && p.a < end)
      .map((p) => ({
        a: upper(start, p.a),
        b: lower(end, p.b),
        state: p.state,
      }));
    const sum = totals(parts),
      legend = [];
    for (const [key, label] of Object.entries(states)) {
      const pct = percent(sum[key], end - start);
      legend.push(
        `<span><i class="key ${key}"></i>${label} ${duration(sum[key])}（${pct.toFixed(2)}%）</span>`,
      );
    }
    $("totals").innerHTML = legend.join("");
    $("timeline").innerHTML = timeline(start, end, parts);
    $("error").textContent = "";
  }

  // datetime-local 只有当地钟点，不带时区。用导出的偏移反算候选时刻，回拨时供用户选两次中的一次。
  const offsets = [
    ...new Set([...periods.map((p) => p.offset), data.endOffset]),
  ];
  function candidates(id) {
    const wall = $(id).valueAsNumber;
    if (!Number.isFinite(wall)) return [];
    const matches = new Set();
    for (const offset of offsets) {
      const t = BigInt(wall - offset * 1000) * ms;
      if (t >= min && t <= max && offsetAt(t) === offset) matches.add(t);
    }
    // 原始端点可能带亚毫秒部分。控件只能显示毫秒，选择原边界时保留精确原值。
    const bound = id === "start" ? min : max;
    if (wall === wallMillis(bound)) {
      for (const t of matches)
        if (offsetAt(t) === offsetAt(bound)) matches.delete(t);
      matches.add(bound);
    }
    return [...matches].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
  }
  function updateOffsets(id, preferred) {
    const select = $(id + "-offset"),
      previous = preferred?.toString() ?? select.value;
    const values = candidates(id);
    select.replaceChildren(
      ...values.map(
        (t) => new Option("UTC" + offsetLabel(offsetAt(t)), String(t)),
      ),
    );
    if (values.some((t) => String(t) === previous)) select.value = previous;
    select.hidden = values.length < 2;
  }
  function restore() {
    for (const [id, t] of [
      ["start", min],
      ["end", max],
    ]) {
      $(id).valueAsNumber = wallMillis(t);
      updateOffsets(id, t);
    }
    render(min, max);
  }
  for (const id of ["start", "end"]) {
    $(id).addEventListener("input", () => {
      updateOffsets(id);
      $("error").textContent = "";
    });
  }
  $("range-form").addEventListener("submit", (e) => {
    e.preventDefault();
    for (const id of ["start", "end"]) updateOffsets(id);
    const left = $("start-offset").value,
      right = $("end-offset").value;
    if (!left || !right || BigInt(left) >= BigInt(right)) {
      $("error").textContent =
        "请选择可选范围内的有效时间，结束时间须晚于开始时间。";
      return;
    }
    render(BigInt(left), BigInt(right));
  });
  $("restore").addEventListener("click", restore);
  restore();
})();
