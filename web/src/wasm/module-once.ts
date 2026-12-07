/** Shares one initialization, while allowing a later attempt after failure. */
export function moduleOnce<T, Input>(initialize: (input?: Input) => Promise<T>): (input?: Input) => Promise<T> {
  let loading: Promise<T> | undefined;
  return input => {
    if (!loading) {
      loading = Promise.resolve().then(() => initialize(input)).catch(error => {
        loading = undefined;
        throw error;
      });
    }
    return loading;
  };
}
