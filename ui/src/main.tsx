import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import React from "react";
import ReactDOM from "react-dom/client";

import "@fontsource-variable/jetbrains-mono/wght.css";

import { App } from "./App";
import { api, loadBuiltInAgents } from "./lib/api";
import "./styles.css";

const queryClient = new QueryClient({
  defaultOptions: { queries: { staleTime: 2_000, retry: 1 } },
});

document.addEventListener("contextmenu", (e) => {
  const editable = e.target instanceof Element && e.target.closest("input, textarea, [contenteditable]");
  if (!editable && !window.getSelection()?.toString()) e.preventDefault();
});

await loadBuiltInAgents();

if (import.meta.env.DEV && window.__WORKI_WS__) {
  void Promise.all([api.wsPing(), api.wsListProjects()])
    .then((replies) => console.info("websocket spike", replies))
    .catch((e) => console.warn("websocket spike", e));
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <QueryClientProvider client={queryClient}>
      <App />
    </QueryClientProvider>
  </React.StrictMode>,
);
