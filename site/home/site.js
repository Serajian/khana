// The small review at the top. The third change is one you should not keep.
const review = document.querySelector(".review");
const words = JSON.parse(review.querySelector("script").textContent);
const lines = [...review.querySelectorAll("li")];
const count = 3;
const [place, previous, next, no, yes] = ["place", "previous", "next", "no", "yes"].map((id) => review.querySelector(`[data-do="${id}"]`));
const footer = review.querySelector("footer");
const [said, restore] = [footer.querySelector("span"), footer.querySelector("button")];
let decided = {};
let at = 1;

function draw() {
  const left = [1, 2, 3].filter((change) => !(change in decided));
  let number = 0;
  for (const line of lines) {
    const change = Number(line.dataset.change);
    const kind = line.dataset.kind;
    const open = change && !(change in decided);
    line.hidden = Boolean(change) && !open && (kind === "add") !== decided[change];
    line.className = open ? kind : "";
    line.classList.toggle("here", open && change === at);
    line.querySelector("i").textContent = open ? { add: "+", del: "-" }[kind] : "";
    const counts = !line.hidden && !(open && kind === "del");
    line.dataset.n = counts ? ++number : "";
  }
  const done = left.length === 0;
  place.textContent = done ? words.none : words.place.replace("{at}", left.indexOf(at) + 1).replace("{of}", left.length);
  for (const button of [previous, next]) button.disabled = left.length < 2;
  for (const button of [no, yes]) button.disabled = done;
  restore.hidden = left.length === count;
  said.textContent = done ? (decided[3] ? words.leaked : words.safe) : left.length === count ? words.start : words.on;
}

function step(by) {
  const left = [1, 2, 3].filter((change) => !(change in decided));
  if (left.length) at = left[(left.indexOf(at) + by + left.length) % left.length];
  draw();
}

function decide(keep) {
  const left = [1, 2, 3].filter((change) => !(change in decided));
  const following = left[left.indexOf(at) + 1] ?? left.find((change) => change !== at);
  decided[at] = keep;
  if (following) at = following;
  draw();
}

previous.onclick = () => step(-1);
next.onclick = () => step(1);
no.onclick = () => decide(false);
yes.onclick = () => decide(true);
restore.onclick = () => { decided = {}; at = 1; draw(); };
addEventListener("keydown", (event) => {
  if (event.key !== "F7") return;
  event.preventDefault();
  step(event.shiftKey ? -1 : 1);
});
draw();

// The page wears the theme you pick, and remembers it.
const shot = document.querySelector("#theme-shot");
const swatches = [...document.querySelectorAll(".swatches button")];
function wear(name) {
  document.documentElement.dataset.theme = name;
  shot.src = shot.src.replace(/theme-\w+\.webp/, `theme-${name.toLowerCase()}.webp`);
  shot.alt = shot.alt.replace(/^\w+/, name);
  for (const button of swatches) button.setAttribute("aria-pressed", button.dataset.theme === name);
}
for (const button of swatches) {
  button.onclick = () => {
    wear(button.dataset.theme);
    try { localStorage.setItem("khana-theme", button.dataset.theme); } catch {}
  };
}
let saved;
try { saved = localStorage.getItem("khana-theme"); } catch {}
wear(swatches.some((button) => button.dataset.theme === saved) ? saved : "Khana");
