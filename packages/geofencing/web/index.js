// @exact/geofencing on the web (LLP 1133.021 D20): no browser implements the
// Geofencing API and a page runs nothing while closed, so the status reads
// `available` false and the list is empty. Neither send reaches here: the page
// runtime fails `addGeofence` with `NotSupportedError`, and `removeGeofence`,
// which answers nothing, does nothing (LLP 1133.004 D5).

export function implementation() {
  return {
    async geofencingStatus() {
      return { available: false, state: 'unknown', apple: null, android: null };
    },
    async geofences() { return []; },
  };
}
