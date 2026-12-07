import { useApp } from "../app/context";
import { Link } from "../app/router";

/** Why a new member sees no channels or signals yet, and what to do. */
export function NotEntitled() {
  const { brand } = useApp();
  return (
    <div className="card empty">
      <h2 className="card-title">No signals for you yet</h2>
      <p>
        Signals start once {brand.name} has confirmed your MT5 account or given you access to a channel. Link your MT5 account on the{" "}
        <Link to="/account">account page</Link>, then ask {brand.name} to confirm it.
      </p>
    </div>
  );
}
