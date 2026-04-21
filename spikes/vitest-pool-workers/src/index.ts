import { handleOrders } from "./routes/orders";

export default {
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);

    if (url.pathname === "/api/orders") {
      return handleOrders();
    }

    return new Response("Not Found", { status: 404 });
  },
};
