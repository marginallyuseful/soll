import http from "node:http";

/** Minimal HTTP server for testing diagnostics_channel recording. */
const server = http.createServer((req, res) => {
	const url = new URL(req.url ?? "/", `http://localhost`);

	if (url.pathname === "/api/orders") {
		res.writeHead(200, { "Content-Type": "application/json" });
		res.end(JSON.stringify({ orders: [{ id: 1, item: "Widget" }] }));
	} else if (url.pathname === "/api/users") {
		res.writeHead(200, { "Content-Type": "application/json" });
		res.end(JSON.stringify({ users: [{ id: 1, name: "Alice" }] }));
	} else if (url.pathname === "/health") {
		res.writeHead(200, { "Content-Type": "text/plain" });
		res.end("ok");
	} else {
		res.writeHead(404);
		res.end("Not found");
	}
});

const port = parseInt(process.env.TEST_SERVER_PORT ?? "0");
server.listen(port, () => {
	const addr = server.address();
	if (addr && typeof addr === "object") {
		console.log(`Server listening on port ${addr.port}`);
		// Write port for test consumption
		process.stdout.write(`PORT=${addr.port}\n`);
	}
});

export { server };
