async function loadData() {
  const res = await fetch("/api/data");
  const json = await res.json();
  const container = document.getElementById("data");
  if (container) {
    container.textContent = json.items.join(", ");
  }
}

loadData();
//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbInNyYy9hcHAudHMiXSwibmFtZXMiOltdLCJtYXBwaW5ncyI6IkFBQUEifQ==
