// @exact/alarms on the web (LLP 1133.030 D14): absent. No web API rings
// through a device's silence or rings while the page is closed, and
// Notification Triggers was abandoned. So the status says alarms are not
// available here, the list is empty, and `requestAlarmPermission` is
// `NotSupportedError`. The page runtime (host/web-js/modules.js) calls this
// outside the agent, and never for the sends that answer nothing: the
// interface lists `web` in their `unsupported`, so they do nothing here
// (LLP 1133.004 D5).

const STATUS = { available: false, state: 'unknown', countdown: false, apple: null, android: null };

export function implementation() {
  return {
    async alarmStatus() { return STATUS; },
    async alarms() { return []; },
    async requestAlarmPermission() { return { error: 'NotSupportedError' }; },
  };
}
