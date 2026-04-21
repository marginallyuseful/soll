import { AutoRouter } from "itty-router";
import { handleUsers } from "./routes/users";
import { handleOrders } from "./routes/orders";

const router = AutoRouter();

router.get("/api/users", handleUsers);
router.get("/api/orders", handleOrders);
router.get("/api/health", () => Response.json({ status: "ok" }));

export default router;
