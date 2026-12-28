import { createEffect } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";

function CratesRedirectPage() {
  const params = Route.useParams();
  const navigate = useNavigate();

  createEffect(() => {
    void navigate({
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId: params().atlasId, _splat: "crates.spec" },
      search: { view: "visual" },
      replace: true,
    });
  });

  return null;
}

export const Route = createFileRoute("/atlases/$atlasId/crates/")({
  component: CratesRedirectPage,
});
