import { APP_VERSION } from "../../types/common";
/**
 * Application footer (UI spec section 16).
 *
 * The offline and privacy statement, and the version badges. No compliance
 * claim is made: the application can state what it does, not what a third party
 * will do with a document afterwards.
 */

export function AppFooter(): JSX.Element {
  return (
    <footer className="footer panel">
      <div className="row">
        <span className="footer__item" title="No network connection is used at any point.">
          <span aria-hidden="true">🔒</span> Processing stays on this device
        </span>
        <span className="footer__item">
          <span aria-hidden="true">⊘</span> No internet required
        </span>
        <span className="footer__item" title="The source document is never modified.">
          <span aria-hidden="true">🛡</span> Original file remains unchanged
        </span>
      </div>

      <div className="row">
        <span>Redactify v{APP_VERSION}</span>
        <span>Secure</span>
        <span>Private</span>
        <span>Offline</span>
      </div>
    </footer>
  );
}
