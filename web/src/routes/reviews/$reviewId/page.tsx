import { createEffect } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import { useWorkbench } from "@/lib/workbench";

function ReviewIndexRedirect() {
  const params = Route.useParams();
  const navigate = useNavigate();
  const wb = useWorkbench();

  createEffect(() => {
    const rev = wb.activeReview();
    const id = params().reviewId;
    if (!rev || rev.meta.id !== id) return;

    if (rev.bundle.spec_diffs.length > 0) {
      void navigate({
        to: "/reviews/$reviewId/diff/$",
        params: { reviewId: id, _splat: rev.bundle.spec_diffs[0].rel_path },
        replace: true,
      });
    } else {
      void navigate({
        to: "/reviews/$reviewId/raw",
        params: { reviewId: id },
        replace: true,
      });
    }
  });

  return null;
}

export const Route = createFileRoute("/reviews/$reviewId/")({
  component: ReviewIndexRedirect,
});
