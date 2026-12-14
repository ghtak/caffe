// 가상 계약. 주문 한 건은 상품 한 종류를 포함한다. 수량 단위는 개다.
// Order.sku는 Inventory.sku를 참조한다. 주문 수량은 양의 정수다.
export interface DB {
  Order: { id: string; sku: string; quantity: number; status: "Paid" | "Cancelled" };
  Inventory: { sku: string; available: number };
}

export interface OrderStore {
  get(id: string): Promise<DB["Order"] | null>;
  cancel(id: string): Promise<void>;
}

export interface InventoryStore {
  get(sku: string): Promise<DB["Inventory"]>;
  restore(sku: string, quantity: number): Promise<void>;
}

export const owners = {
  Order: "OrderStore",
  Inventory: "InventoryStore",
} as const satisfies Record<keyof DB, "OrderStore" | "InventoryStore">;

export type Req = { orderId: string };
export type Res = { kind: "Cancelled"; orderId: string };
export type Err = "ORDER_NOT_FOUND" | "INVALID_STATUS" | "STORE_FAILURE";

export interface CancelOrder {
  execute(req: Req): Promise<Res | Err>;
}

export const ERROR_POLICY = {
  ORDER_NOT_FOUND: { http: 404, effect: "noWrite" },
  INVALID_STATUS: { http: 409, effect: "noWrite" },
  STORE_FAILURE: { http: 500, effect: "rollback" },
} as const satisfies Record<Err, { http: number; effect: "noWrite" | "rollback" }>;

type OperationSpec = {
  reads: Record<string, string>;
  requires: readonly { condition: string; error: Err }[];
  transaction: { mode: "atomic"; writes: readonly (keyof DB)[] };
  ensures: readonly string[];
  returns: { kind: Res["kind"]; orderId: { from: keyof Req } };
  onFailure: { storeError: Err; unchanged: readonly (keyof DB)[] };
};

export const operation = {
  reads: {
    order: "OrderStore.get(req.orderId)",
    inventory: "조건 통과 후 InventoryStore.get(order.sku)",
  },
  requires: [
    { condition: "order != null", error: "ORDER_NOT_FOUND" },
    { condition: "order.status == Paid", error: "INVALID_STATUS" },
  ],
  transaction: { mode: "atomic", writes: ["Order", "Inventory"] },
  ensures: [
    "order.status == Cancelled",
    "inventory.available == before(inventory.available) + before(order.quantity)",
    "위 두 필드 외에 변경된 값이나 추가·삭제된 행이 없다",
  ],
  returns: { kind: "Cancelled", orderId: { from: "orderId" } },
  onFailure: { storeError: "STORE_FAILURE", unchanged: ["Order", "Inventory"] },
} as const satisfies OperationSpec;

type State = { order: DB["Order"] | null; inventory: DB["Inventory"] };
type Case = {
  id: string;
  given: State & { req: Req; fault?: "InventoryStore.restore" };
  expect: State & { result: Res | Err };
} & (
  | { kind: "contract"; expect: { result: Res } }
  | { kind: "edge"; expect: { result: Err } }
);

const req = { orderId: "O1" };
const paid = { id: "O1", sku: "A", quantity: 3, status: "Paid" } as const;
const cancelled = { ...paid, status: "Cancelled" } as const;
const reserved = { sku: "A", available: 7 };
const restored = { sku: "A", available: 10 };

export const VERIFICATION_CASES = [
  {
    id: "cancel-paid", kind: "contract",
    given: { req, order: paid, inventory: reserved },
    expect: { result: { kind: "Cancelled", orderId: "O1" }, order: cancelled, inventory: restored },
  },
  {
    id: "missing-order", kind: "edge",
    given: { req, order: null, inventory: reserved },
    expect: { result: "ORDER_NOT_FOUND", order: null, inventory: reserved },
  },
  {
    id: "cancel-again", kind: "edge",
    given: { req, order: cancelled, inventory: restored },
    expect: { result: "INVALID_STATUS", order: cancelled, inventory: restored },
  },
  {
    id: "restore-failed", kind: "edge",
    given: { req, order: paid, inventory: reserved, fault: "InventoryStore.restore" },
    expect: { result: "STORE_FAILURE", order: paid, inventory: reserved },
  },
] as const satisfies readonly Case[];
