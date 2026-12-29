// Around every page: its document and styles.
export function render(state, html) {
  const title = state.data?.title ? `${state.data.title} · {{title}}` : "{{title}}";
  return html`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
<link rel="stylesheet" href="/_/tw.css">
<link rel="stylesheet" href="/_/theme.css">
</head>
<body class="bg-background text-foreground antialiased">
<nav class="mx-auto flex max-w-2xl gap-4 p-4 text-sm">
  <a class="font-semibold" href="/">{{title}}</a>
  <a href="/todos">Todos</a>
  <a href="/about">About</a>
</nav>
<main class="mx-auto flex max-w-2xl flex-col gap-4 p-4">${state.content}</main>
</body>
</html>`;
}
