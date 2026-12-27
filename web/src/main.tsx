import "./index.css";

import { render } from "solid-js/web";
import { createRouter, RouterProvider } from "@tanstack/solid-router";
import { routeTree } from "@/generated/routeTree.gen";

const router = createRouter({
  routeTree,
  defaultPreload: "intent",
  scrollRestoration: true,
});

declare module "@tanstack/solid-router" {
  interface Register {
    router: typeof router;
  }
}

const root = document.getElementById("root");
if (!root) {
  throw new Error("Root element #root was not found");
}

render(() => <RouterProvider router={router} />, root);
