import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ApiError, takeTokenFromAddress } from "./api";
import { App } from "./App";
import { applyTheme, loadTheme } from "./theme";
import "./style.css";

takeTokenFromAddress();
applyTheme(loadTheme());

// A browser drops its requests when the network changes (Wi-Fi, a VPN), even those to this
// computer: a question that got no answer at all is asked again. A refusal is not.
const lost = (n: number, e: Error) => n < 4 && e instanceof ApiError && e.status === 0;

const qc = new QueryClient({
  defaultOptions: { queries: { retry: lost, retryDelay: (n) => 300 * 2 ** n, refetchOnWindowFocus: false, staleTime: 30_000 } },
});

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={qc}>
      <App />
    </QueryClientProvider>
  </StrictMode>,
);
