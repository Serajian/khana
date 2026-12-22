// What mdBook has no setting for: the way home, the other language, Khana's themes, and Persian labels.
const persian = document.documentElement.lang === "fa";
const label = (selector, text) => {
  for (const element of document.querySelectorAll(selector)) {
    element.title = text;
    element.setAttribute("aria-label", text);
  }
};

const home = document.createElement("a");
home.href = persian ? "../fa/" : "../";
home.innerHTML = `<img src="../assets/logo.svg" alt="">${persian ? "خوانا" : "Khana"}`;
document.querySelector(".menu-title").replaceChildren(home);

const other = document.createElement("a");
other.className = "language icon-button";
other.lang = other.hreflang = persian ? "en" : "fa";
other.href = location.pathname.split("/").pop().replace(/^/, persian ? "../guide/" : "../guide-fa/");
other.textContent = persian ? "English" : "فارسی";
document.querySelector(".right-buttons").prepend(other);

const list = document.querySelector("#mdbook-theme-list");
const root = document.documentElement;
// mdBook puts the focus on the button of its own theme, navy, when the menu opens.
list.replaceChildren(...["Khana", "Dusk", "Dark", "Midnight", "Nord", "Paper", "Sage", "Light"].map((name) => {
  const row = document.createElement("li");
  row.role = "none";
  row.innerHTML = `<button ${name === "Khana" ? 'id="mdbook-theme-navy"' : ""} role="menuitemradio" class="wear" aria-checked="${name === (root.dataset.theme ?? "Khana")}">${name}</button>`;
  row.firstChild.onclick = ({ target }) => {
    root.dataset.theme = name;
    for (const button of list.querySelectorAll("button")) button.ariaChecked = button === target;
    try { localStorage.setItem("khana-theme", name); } catch {}
  };
  return row;
}));

if (persian) {
  label("#mdbook-sidebar-toggle", "فهرست");
  label("#mdbook-theme-toggle", "تم");
  label("#mdbook-search-toggle", "جست‌وجو");
  label('.right-buttons a[rel="edit"]', "پیشنهاد ویرایش این صفحه");
  label('a[rel="prev"]', "صفحه‌ی قبل");
  label('a[rel~="next"]', "صفحه‌ی بعد");
  document.querySelector("#mdbook-searchbar").placeholder = "جست‌وجو در راهنما";

  // mdBook's search drops every letter that is not Latin, but its index holds the texts. Look in those.
  const plain = (text) => text.toLowerCase().replaceAll("\u200c", "").replaceAll("ي", "ی").replaceAll("ك", "ک");
  elasticlunr.Index.load = ({ documentStore: { docs } }) => ({
    search(asked) {
      const words = plain(asked).split(/\s+/).filter(Boolean);
      return Object.entries(docs)
        .filter(([, doc]) => words.every((word) => plain(`${doc.breadcrumbs} ${doc.body}`).includes(word)))
        .map(([ref, doc]) => ({ ref, doc, score: words.filter((word) => plain(doc.title).includes(word)).length }))
        .sort((one, two) => two.score - one.score);
    },
  });
}
