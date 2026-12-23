<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { isPermissionGranted, requestPermission } from '@tauri-apps/plugin-notification';
  import { api } from '../lib/api';
  import { preferences, type ThemePreference } from '../lib/stores';
  import { applyThemePreference } from '../lib/theme';
  import { pushToast } from '../lib/toasts';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import ProjectMultiSelect from '../components/ProjectMultiSelect.svelte';
  import type { AppInfo, JiraConfig, JiraProjectInfo, OAuthConfig } from '../lib/types';

  type ConnectionStatus = 'unknown' | 'verifying' | 'connected' | 'error';
  type PermissionStatus = 'unknown' | 'granted' | 'denied' | 'default';

  function toErrorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  function normalizeProjects(keys: string[]): string[] {
    const seen = new Set<string>();
    const result: string[] = [];
    for (const raw of keys) {
      const key = raw.trim().toUpperCase();
      if (key && !seen.has(key)) {
        seen.add(key);
        result.push(key);
      }
    }
    return result;
  }

  function parseProjectsInput(raw: string): string[] {
    return normalizeProjects(raw.split(','));
  }

  // Jira configuration
  let jiraConfigured = $state(false);
  let showJiraForm = $state(false);
  let jiraConfig: JiraConfig = $state({
    url: '',
    user: '',
    auth_type: 'token',
    token: '',
    projects: [],
  });
  let originalToken = '';
  let selectedProjects = $state<string[]>([]);
  let manualProjectInput = $state('');
  let projectList = $state<JiraProjectInfo[]>([]);
  let projectsLoading = $state(false);
  let projectsError = $state('');
  let testingConnection = $state(false);
  let connectionResult = $state('');
  let connectionResultIsError = $state(false);
  let savingConfig = $state(false);
  let connectionStatus: ConnectionStatus = $state('unknown');
  let connectionError = $state('');
  let syncResult = $state('');
  let syncResultIsError = $state(false);
  let showRemoveConfirm = $state(false);
  let removingConfig = $state(false);
  let removeError = $state('');

  // OAuth configuration
  let oauthConfig: OAuthConfig = $state({
    client_id: '',
    client_secret: '',
  });
  let oauthInProgress = $state(false);
  let oauthResult = $state('');
  let oauthResultIsError = $state(false);

  // Preferences
  let defaultProjectInput = $state('');

  $effect(() => {
    defaultProjectInput = $preferences.defaultProject;
  });

  // Data & recovery
  let appInfo = $state<AppInfo | null>(null);
  let appInfoError = $state('');
  let backupBusy = $state(false);
  let openFolderBusy = $state(false);
  let exportBusy = $state<'csv' | 'json' | null>(null);
  let dataMessage = $state('');
  let dataError = $state('');

  // Notifications & sleep
  let testingNotification = $state(false);
  let notificationPermission = $state<PermissionStatus>('unknown');
  let requestingPermission = $state(false);

  const mergedProjects = $derived(normalizeProjects([...selectedProjects, ...parseProjectsInput(manualProjectInput)]));

  const projectOptions = $derived.by(() => {
    const keys = new Set<string>([...selectedProjects, ...projectList.map((project) => project.key)]);
    return Array.from(keys).sort();
  });

  const showManualProjectEntry = $derived(
    projectsError !== '' || !jiraConfigured || (!projectsLoading && projectList.length === 0)
  );

  const notificationStatusText = $derived.by(() => {
    switch (notificationPermission) {
      case 'granted':
        return 'Notifications are allowed.';
      case 'denied':
        return 'Notifications are blocked. Allow them in system settings.';
      case 'default':
        return 'Notifications are not enabled yet.';
      default:
        return 'Unable to check notification permission.';
    }
  });

  onMount(() => {
    void loadJiraConfig();
    void loadAppInfo();
    void refreshNotificationPermission();
  });

  async function loadJiraConfig() {
    try {
      const config = await api.getJiraConfig();
      if (config) {
        jiraConfigured = true;
        jiraConfig = { ...config, projects: config.projects ?? [] };
        selectedProjects = normalizeProjects(jiraConfig.projects);
        originalToken = config.token;
        await verifyStoredConnection();
        await loadProjects();
      }
    } catch (error) {
      console.error('Failed to load Jira config:', error);
    }
  }

  async function loadProjects() {
    if (!jiraConfigured) {
      projectList = [];
      projectsError = '';
      return;
    }
    projectsLoading = true;
    projectsError = '';
    try {
      projectList = await api.listJiraProjects();
    } catch (error) {
      projectList = [];
      projectsError = toErrorMessage(error);
    } finally {
      projectsLoading = false;
    }
  }

  async function verifyStoredConnection() {
    connectionStatus = 'verifying';
    connectionError = '';
    try {
      await api.verifyJiraConnection();
      connectionStatus = 'connected';
    } catch (error) {
      connectionStatus = 'error';
      connectionError = toErrorMessage(error);
    }
  }

  async function testConnection() {
    testingConnection = true;
    connectionResult = '';
    connectionResultIsError = false;
    try {
      // Create a test config with the actual token
      const testConfig = {
        ...jiraConfig,
        token: jiraConfig.token === '***' ? '' : jiraConfig.token,
      };

      if (!testConfig.token) {
        connectionResult = 'Please enter a token or OAuth token first';
        connectionResultIsError = true;
        return;
      }

      const result = await api.testJiraConnection(testConfig);
      connectionResult = result;
    } catch (error) {
      connectionResult = `Connection test failed: ${error}`;
      connectionResultIsError = true;
    } finally {
      testingConnection = false;
    }
  }

  async function persistJiraConfig(
    message: string,
    toastMessage: string,
    options: { verify?: boolean; reloadProjects?: boolean } = {}
  ) {
    savingConfig = true;
    syncResult = '';
    syncResultIsError = false;
    try {
      // Only save if token was actually changed (not the placeholder)
      const projects = mergedProjects;
      const configToSave = {
        ...jiraConfig,
        projects,
        token: jiraConfig.token === '***' ? originalToken : jiraConfig.token,
      };

      await api.saveJiraConfig(configToSave);
      jiraConfig = { ...configToSave };
      selectedProjects = projects;
      manualProjectInput = '';
      jiraConfigured = true;
      showJiraForm = false;
      originalToken = configToSave.token;
      syncResult = message;
      pushToast(toastMessage, 'success');
      if (options.verify !== false) {
        await verifyStoredConnection();
      }
      if (options.reloadProjects !== false) {
        await loadProjects();
      }
    } catch (error) {
      syncResult = `Failed to save configuration: ${error}`;
      syncResultIsError = true;
      pushToast('Failed to save Jira configuration', 'error');
    } finally {
      savingConfig = false;
    }
  }

  async function saveJiraConfig() {
    await persistJiraConfig(
      'Jira configuration saved. Restart required to apply Jira connection changes.',
      'Jira configuration saved'
    );
  }

  async function saveProjects() {
    await persistJiraConfig(
      'Projects saved. Restart required to apply project filter changes.',
      'Projects saved',
      { verify: false, reloadProjects: false }
    );
  }

  function addManualProjects() {
    const parsed = parseProjectsInput(manualProjectInput);
    if (parsed.length === 0) {
      return;
    }
    selectedProjects = normalizeProjects([...selectedProjects, ...parsed]);
    manualProjectInput = '';
  }

  function removeJiraConfig() {
    removeError = '';
    showRemoveConfirm = true;
  }

  function closeRemoveConfirm() {
    if (removingConfig) {
      return;
    }
    showRemoveConfirm = false;
    removeError = '';
  }

  async function confirmRemoveJiraConfig() {
    removingConfig = true;
    removeError = '';
    try {
      await api.removeJiraConfig();
      jiraConfigured = false;
      showJiraForm = false;
      jiraConfig = {
        url: '',
        user: '',
        auth_type: 'token',
        token: '',
        projects: [],
      };
      selectedProjects = [];
      manualProjectInput = '';
      projectList = [];
      projectsError = '';
      originalToken = '';
      connectionStatus = 'unknown';
      connectionError = '';
      syncResult = 'Jira configuration removed. Restart the app to work in local-only mode.';
      syncResultIsError = false;
      showRemoveConfirm = false;
      pushToast('Jira configuration removed', 'success');
    } catch (error) {
      removeError = `Failed to remove configuration: ${error}`;
    } finally {
      removingConfig = false;
    }
  }

  async function startOAuthFlow() {
    if (!oauthConfig.client_id || !oauthConfig.client_secret) {
      oauthResult = 'Please enter both Client ID and Client Secret';
      oauthResultIsError = true;
      return;
    }

    oauthInProgress = true;
    oauthResult = 'Opening browser for authorization...';
    oauthResultIsError = false;

    try {
      // Start OAuth flow — opens the browser and waits for the callback
      const { code: authCode, redirect_uri: redirectUri } = await api.startOAuthFlow(oauthConfig);

      oauthResult = 'Exchanging authorization code for access token...';

      // Exchange auth code for access token (redirect_uri must match the one used above)
      const tokenResponse = await api.exchangeOAuthCode(authCode, redirectUri, oauthConfig);

      oauthResult = 'Getting user information...';

      // Get user info and Jira URL
      const userInfoJson = await api.getOAuthUserInfo(tokenResponse.access_token);
      const userInfo = JSON.parse(userInfoJson);

      // Fill in the form with OAuth info
      jiraConfig.url = userInfo.jiraUrl;
      jiraConfig.user = userInfo.email;
      jiraConfig.auth_type = 'oauth';
      jiraConfig.token = tokenResponse.access_token;

      oauthResult = `Successfully connected as ${userInfo.displayName}!`;
      connectionResult = `Connected to ${userInfo.jiraUrl}`;
      connectionResultIsError = false;

      // Save the configuration
      await saveJiraConfig();
    } catch (error) {
      oauthResult = `OAuth failed: ${error}`;
      oauthResultIsError = true;
    } finally {
      oauthInProgress = false;
    }
  }

  // Preferences handlers
  function handle24HourChange(event: Event) {
    preferences.setUse24Hour((event.currentTarget as HTMLInputElement).checked);
    pushToast('Preferences saved', 'success');
  }

  function selectTheme(value: ThemePreference) {
    preferences.setThemePreference(value);
    applyThemePreference(value);
    pushToast('Preferences saved', 'success');
  }

  function handleFirstDayChange(event: Event) {
    const value = Number((event.currentTarget as HTMLSelectElement).value);
    preferences.setFirstDayOfWeek(value === 0 ? 0 : 1);
    pushToast('Preferences saved', 'success');
  }

  function saveDefaultProject() {
    const value = defaultProjectInput.trim().toUpperCase();
    defaultProjectInput = value;
    preferences.setDefaultProject(value);
    pushToast('Preferences saved', 'success');
  }

  function handleConfirmJiraDeleteChange(event: Event) {
    preferences.setConfirmJiraDelete((event.currentTarget as HTMLInputElement).checked);
    pushToast('Preferences saved', 'success');
  }


  // Data & recovery handlers
  async function loadAppInfo() {
    try {
      appInfo = await api.getAppInfo();
      appInfoError = '';
    } catch (error) {
      appInfo = null;
      appInfoError = toErrorMessage(error);
    }
  }

  async function copyText(text: string, label: string) {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text);
        pushToast(`${label} copied`, 'success');
        return;
      }
    } catch {
      // Fall through to the legacy copy fallback.
    }

    try {
      const textarea = document.createElement('textarea');
      textarea.value = text;
      textarea.setAttribute('readonly', '');
      textarea.style.position = 'fixed';
      textarea.style.opacity = '0';
      document.body.appendChild(textarea);
      textarea.select();
      const copied = document.execCommand('copy');
      document.body.removeChild(textarea);
      if (copied) {
        pushToast(`${label} copied`, 'success');
        return;
      }
    } catch {
      // Fall through to the error toast.
    }

    pushToast(`Could not copy ${label.toLowerCase()}`, 'error');
  }

  async function makeBackup() {
    backupBusy = true;
    dataMessage = '';
    dataError = '';
    try {
      const path = await api.backupDatabaseNow();
      if (path) {
        dataMessage = `Backup created: ${path}`;
        pushToast('Backup created', 'success');
      } else {
        dataMessage = 'No database file exists yet, so there is nothing to back up.';
        pushToast('No database to back up', 'info');
      }
    } catch (error) {
      dataError = `Backup failed: ${toErrorMessage(error)}`;
      pushToast('Backup failed', 'error');
    } finally {
      backupBusy = false;
    }
  }

  async function openBackupFolder() {
    openFolderBusy = true;
    dataMessage = '';
    dataError = '';
    try {
      await api.openBackupFolder();
      dataMessage = 'Opened the backup folder.';
    } catch (error) {
      dataError = `Could not open backup folder: ${toErrorMessage(error)}`;
      pushToast('Could not open backup folder', 'error');
    } finally {
      openFolderBusy = false;
    }
  }

  async function handleExport(format: 'csv' | 'json') {
    exportBusy = format;
    dataMessage = '';
    dataError = '';
    try {
      const path = await api.exportSessions(format);
      dataMessage = `Exported ${format.toUpperCase()} to ${path}`;
      pushToast(`Exported ${format.toUpperCase()}`, 'success');
    } catch (error) {
      dataError = `Export failed: ${toErrorMessage(error)}`;
      pushToast('Export failed', 'error');
    } finally {
      exportBusy = null;
    }
  }

  // Notifications & sleep handlers
  async function refreshNotificationPermission() {
    try {
      notificationPermission = (await isPermissionGranted()) ? 'granted' : 'default';
    } catch {
      notificationPermission = 'unknown';
    }
  }

  async function enableNotifications() {
    requestingPermission = true;
    try {
      const result = await requestPermission();
      notificationPermission = result;
      if (result === 'granted') {
        pushToast('Notifications enabled', 'success');
      } else {
        pushToast('Notification permission was not granted', 'error');
      }
    } catch (error) {
      notificationPermission = 'unknown';
      pushToast(`Could not request notification permission: ${toErrorMessage(error)}`, 'error');
    } finally {
      requestingPermission = false;
    }
  }

  async function testNotification() {
    testingNotification = true;
    try {
      await invoke('test_sleep_notification');
      pushToast('Test notification sent', 'success');
    } catch (error) {
      pushToast(`Failed to send test notification: ${toErrorMessage(error)}`, 'error');
    } finally {
      testingNotification = false;
    }
  }
</script>

<div class="settings-view">
  <!-- 1. Jira connection -->
  <section class="settings-card" aria-labelledby="settings-jira-heading">
    <h2 id="settings-jira-heading">Jira connection</h2>

    {#if jiraConfigured && !showJiraForm}
      <div class={{ 'config-status': true, 'error-state': connectionStatus === 'error' }}>
        <div class="status-indicator {connectionStatus}" aria-hidden="true"></div>
        <div class="status-body">
          {#if connectionStatus === 'verifying'}
            <div class="status-text">Verifying connection to {jiraConfig.url}…</div>
          {:else if connectionStatus === 'connected'}
            <div class="status-text">Connected to {jiraConfig.url}</div>
            <div class="status-subtext">User: {jiraConfig.user}</div>
            <div class="status-subtext">
              Projects: {jiraConfig.projects.length > 0 ? jiraConfig.projects.join(', ') : 'All projects'}
            </div>
          {:else if connectionStatus === 'error'}
            <div class="status-text status-text-error">Cannot reach {jiraConfig.url}</div>
            <div class="status-subtext status-subtext-error">{connectionError}</div>
          {:else}
            <div class="status-text">Configured for {jiraConfig.url}</div>
            <div class="status-subtext">User: {jiraConfig.user}</div>
            <div class="status-subtext">
              Projects: {jiraConfig.projects.length > 0 ? jiraConfig.projects.join(', ') : 'All projects'}
            </div>
          {/if}
        </div>
        {#if connectionStatus === 'error'}
          <button type="button" class="btn btn-secondary retry-btn" onclick={verifyStoredConnection}>
            Retry
          </button>
        {/if}
      </div>

      <div class="button-group">
        <button type="button" class="btn btn-secondary" onclick={() => (showJiraForm = true)}>
          Edit Configuration
        </button>
        <button type="button" class="btn btn-danger" onclick={removeJiraConfig}>
          Remove Configuration
        </button>
      </div>
    {:else}
      <div class="jira-form">
        <div class="form-group">
          <label for="jiraUrl">Jira URL</label>
          <input
            id="jiraUrl"
            class="input"
            type="url"
            placeholder="https://your-domain.atlassian.net"
            bind:value={jiraConfig.url}
          />
        </div>

        <div class="form-group">
          <label for="jiraUser">Email / Username</label>
          <input
            id="jiraUser"
            class="input"
            type="text"
            placeholder="your-email@example.com"
            bind:value={jiraConfig.user}
          />
        </div>

        <fieldset class="field-group">
          <legend>Authentication Type</legend>
          <div class="radio-group">
            <label class="radio-label">
              <input type="radio" bind:group={jiraConfig.auth_type} value="token" />
              API Token (Recommended)
            </label>
            <label class="radio-label">
              <input type="radio" bind:group={jiraConfig.auth_type} value="oauth" />
              OAuth 2.0
            </label>
          </div>
        </fieldset>

        {#if jiraConfig.auth_type === 'oauth'}
          <div class="oauth-section">
            <p class="help-text">
              You need to create an OAuth 2.0 (3LO) app in your Atlassian account first.
              <a
                href="https://developer.atlassian.com/console/myapps/"
                target="_blank"
                rel="noopener noreferrer"
              >
                Create OAuth app
              </a>
            </p>

            <div class="form-group">
              <label for="oauthClientId">Client ID</label>
              <input
                id="oauthClientId"
                class="input"
                type="text"
                placeholder="Enter your OAuth Client ID"
                bind:value={oauthConfig.client_id}
              />
            </div>

            <div class="form-group">
              <label for="oauthClientSecret">Client Secret</label>
              <input
                id="oauthClientSecret"
                class="input"
                type="password"
                placeholder="Enter your OAuth Client Secret"
                bind:value={oauthConfig.client_secret}
              />
            </div>

            <div class="oauth-info">
              <strong>Important:</strong> Set your OAuth app's callback URL to:
              <code>http://127.0.0.1:8080/callback</code>
            </div>

            <button
              type="button"
              class="btn btn-primary oauth-button"
              onclick={startOAuthFlow}
              disabled={oauthInProgress}
            >
              {oauthInProgress ? 'Connecting…' : 'Connect with Atlassian OAuth'}
            </button>

            {#if oauthResult}
              <div
                class={oauthResultIsError ? 'result-message error' : 'result-message'}
                role="status"
              >
                {oauthResult}
              </div>
            {/if}

            {#if jiraConfigured}
              <button
                type="button"
                class="btn btn-secondary cancel-btn"
                onclick={() => (showJiraForm = false)}
                disabled={oauthInProgress}
              >
                Cancel
              </button>
            {/if}
          </div>
        {:else}
          <div class="form-group">
            <label for="jiraToken">API Token</label>
            <input
              id="jiraToken"
              class="input"
              type="password"
              placeholder="Enter your Jira API token"
              bind:value={jiraConfig.token}
            />
            <div class="help-text">
              <a
                href="https://id.atlassian.com/manage-profile/security/api-tokens"
                target="_blank"
                rel="noopener noreferrer"
              >
                Generate API token
              </a>
            </div>
          </div>

          <div class="button-group">
            <button
              type="button"
              class="btn btn-secondary"
              onclick={testConnection}
              disabled={testingConnection}
            >
              {testingConnection ? 'Testing…' : 'Test Connection'}
            </button>
            <button
              type="button"
              class="btn btn-primary"
              onclick={saveJiraConfig}
              disabled={savingConfig}
            >
              {savingConfig ? 'Saving…' : 'Save Configuration'}
            </button>
            {#if jiraConfigured}
              <button
                type="button"
                class="btn btn-secondary"
                onclick={() => (showJiraForm = false)}
                disabled={savingConfig}
              >
                Cancel
              </button>
            {/if}
          </div>

          {#if connectionResult}
            <div
              class={connectionResultIsError
                ? 'result-message inline-result error'
                : 'result-message inline-result'}
              role={connectionResultIsError ? 'alert' : 'status'}
            >
              {connectionResult}
            </div>
          {/if}
        {/if}
      </div>
    {/if}

    {#if syncResult}
      <div
        class={syncResultIsError ? 'result-message error' : 'result-message'}
        role={syncResultIsError ? 'alert' : 'status'}
      >
        {syncResult}
      </div>
    {/if}

    <p class="restart-note">
      <strong>Restart required to apply Jira connection changes.</strong>
      Connection settings are read when the app starts, so restart Timesheet after saving for the
      new Jira connection to take effect.
    </p>
  </section>

  <!-- 2. Projects / Spaces -->
  <section class="settings-card" aria-labelledby="settings-projects-heading">
    <h2 id="settings-projects-heading">Projects / Spaces</h2>
    <p class="section-help">
      Choose which Jira projects feed the issue list. Leave empty to use all projects.
    </p>

    <ProjectMultiSelect
      projects={projectList}
      selected={selectedProjects}
      loading={projectsLoading}
      error={projectsError}
      onChange={(keys) => (selectedProjects = keys)}
    />

    {#if projectsError && jiraConfigured}
      <div class="button-group project-actions">
        <button type="button" class="btn btn-secondary" onclick={() => void loadProjects()}>
          Retry loading projects
        </button>
      </div>
    {/if}

    {#if showManualProjectEntry}
      <div class="manual-project-entry">
        <label for="manualProjects">Add project keys manually</label>
        <div class="manual-row">
          <input
            id="manualProjects"
            class="input"
            type="text"
            placeholder="e.g. TIME, BTS"
            bind:value={manualProjectInput}
            onkeydown={(event) => {
              if (event.key === 'Enter') {
                event.preventDefault();
                addManualProjects();
              }
            }}
          />
          <button type="button" class="btn btn-secondary" onclick={addManualProjects}>
            Add
          </button>
        </div>
        <p class="help-text">
          {#if !jiraConfigured}
            Project fetch is unavailable in local-only mode or before Jira is configured. Enter
            project keys separated by commas; they are saved when you save the Jira connection.
          {:else}
            Project list could not be fetched. Enter project keys separated by commas.
          {/if}
        </p>
      </div>
    {/if}

    {#if jiraConfigured && !showJiraForm}
      <div class="button-group project-actions">
        <button
          type="button"
          class="btn btn-primary"
          onclick={saveProjects}
          disabled={savingConfig}
        >
          {savingConfig ? 'Saving…' : 'Save Projects'}
        </button>
      </div>
    {:else}
      <p class="help-text">
        {#if !jiraConfigured}
          Save the Jira connection to apply the selected projects.
        {:else}
          Projects are saved together with the Jira configuration.
        {/if}
      </p>
    {/if}
  </section>

  <!-- 3. Preferences -->
  <section class="settings-card" aria-labelledby="settings-preferences-heading">
    <h2 id="settings-preferences-heading">Preferences</h2>

    <div class="form-group">
      <label class="checkbox-label" for="settings-24h">
        <input
          id="settings-24h"
          type="checkbox"
          checked={$preferences.use24HourFormat}
          onchange={handle24HourChange}
        />
        Use 24-hour clock
      </label>
      <p class="help-text">
        When enabled, times are displayed in 24-hour format (e.g. 13:00 instead of 1:00 PM).
      </p>
    </div>

    <fieldset class="field-group">
      <legend id="settings-theme-label">Theme</legend>
      <div class="radio-group theme-group" role="radiogroup" aria-labelledby="settings-theme-label">
        <label class="radio-label">
          <input
            type="radio"
            name="theme"
            value="system"
            checked={$preferences.themePreference === 'system'}
            onchange={() => selectTheme('system')}
          />
          System
        </label>
        <label class="radio-label">
          <input
            type="radio"
            name="theme"
            value="light"
            checked={$preferences.themePreference === 'light'}
            onchange={() => selectTheme('light')}
          />
          Light
        </label>
        <label class="radio-label">
          <input
            type="radio"
            name="theme"
            value="dark"
            checked={$preferences.themePreference === 'dark'}
            onchange={() => selectTheme('dark')}
          />
          Dark
        </label>
      </div>
    </fieldset>

    <div class="form-group">
      <label for="settings-first-day">First day of week</label>
      <select
        id="settings-first-day"
        class="select"
        value={$preferences.firstDayOfWeek}
        onchange={handleFirstDayChange}
      >
        <option value={0}>Sunday</option>
        <option value={1}>Monday</option>
      </select>
    </div>

    <div class="form-group">
      <label for="settings-default-project">Default project for timer</label>
      <input
        id="settings-default-project"
        class="input"
        type="text"
        list="settings-project-options"
        placeholder="All projects"
        autocomplete="off"
        bind:value={defaultProjectInput}
        onchange={saveDefaultProject}
      />
      <datalist id="settings-project-options">
        {#each projectOptions as key (key)}
          <option value={key}></option>
        {/each}
      </datalist>
      <p class="help-text">
        Filters the timer's issue picker to this project key. Leave empty to show all projects.
      </p>
    </div>

    <div class="form-group">
      <label class="checkbox-label" for="settings-confirm-jira-delete">
        <input
          id="settings-confirm-jira-delete"
          type="checkbox"
          checked={$preferences.confirmJiraDelete}
          onchange={handleConfirmJiraDeleteChange}
        />
        Confirm before deleting from Jira
      </label>
    </div>
  </section>

  <!-- 4. Data & recovery -->
  <section class="settings-card" aria-labelledby="settings-data-heading">
    <h2 id="settings-data-heading">Data &amp; recovery</h2>

    <div class="data-paths">
      {#if appInfo}
        <div class="path-row">
          <div class="path-label">Database file</div>
          <div class="path-value-row">
            <code class="path-value">{appInfo.database_path}</code>
            <button
              type="button"
              class="btn btn-secondary"
              aria-label="Copy database path"
              onclick={() => copyText(appInfo?.database_path ?? '', 'Database path')}
            >
              Copy
            </button>
          </div>
        </div>
        <div class="path-row">
          <div class="path-label">Configuration folder</div>
          <div class="path-value-row">
            <code class="path-value">{appInfo.config_path}</code>
            <button
              type="button"
              class="btn btn-secondary"
              aria-label="Copy configuration folder"
              onclick={() => copyText(appInfo?.config_path ?? '', 'Configuration folder')}
            >
              Copy
            </button>
          </div>
        </div>
      {:else if appInfoError}
        <div class="result-message error" role="alert">
          {appInfoError}
          <button type="button" class="btn btn-secondary inline-retry" onclick={() => void loadAppInfo()}>
            Retry
          </button>
        </div>
      {:else}
        <p class="state-text" role="status">Loading data paths…</p>
      {/if}
    </div>

    <div class="button-group">
      <button type="button" class="btn btn-primary" onclick={() => void makeBackup()} disabled={backupBusy}>
        {backupBusy ? 'Backing up…' : 'Backup now'}
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => void openBackupFolder()}
        disabled={openFolderBusy}
      >
        {openFolderBusy ? 'Opening…' : 'Open backup folder'}
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => void handleExport('csv')}
        disabled={exportBusy !== null}
      >
        {exportBusy === 'csv' ? 'Exporting…' : 'Export CSV'}
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => void handleExport('json')}
        disabled={exportBusy !== null}
      >
        {exportBusy === 'json' ? 'Exporting…' : 'Export JSON'}
      </button>
    </div>

    {#if dataMessage}
      <div class="result-message" role="status">{dataMessage}</div>
    {/if}
    {#if dataError}
      <div class="result-message error" role="alert">{dataError}</div>
    {/if}

    <p class="section-help data-explanation">
      In local-only mode your sessions are stored only on this computer and nothing is sent to
      Jira. Legacy databases are migrated automatically when the app starts, and a backup copy is
      created next to the database before each migration. Backups are written alongside the
      database file; exports are written to an <code>exports</code> folder next to it.
    </p>
  </section>

  <!-- 5. Notifications & sleep -->
  <section class="settings-card" aria-labelledby="settings-notifications-heading">
    <h2 id="settings-notifications-heading">Notifications &amp; sleep</h2>

    <div class="form-group">
      <div class="status-inline">
        <span class="permission-label">Notification permission:</span>
        <span class="permission-status permission-{notificationPermission}">
          {notificationStatusText}
        </span>
      </div>
      {#if notificationPermission !== 'granted'}
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => void enableNotifications()}
          disabled={requestingPermission}
        >
          {requestingPermission ? 'Requesting…' : 'Enable notifications'}
        </button>
      {/if}
    </div>

    <div class="form-group">
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => void testNotification()}
        disabled={testingNotification}
      >
        {testingNotification ? 'Sending…' : 'Test sleep notification'}
      </button>
      <p class="help-text">
        When your computer wakes from sleep while a timer is running, a notification appears with
        a reminder to choose what happened. The preview reads:
        <em>“💤 System Wake - Timer Active — Your computer was asleep for 15m. Check the menubar to
        continue or stop your timer.”</em>
      </p>
    </div>
  </section>

  <!-- 6. About -->
  <section class="settings-card" aria-labelledby="settings-about-heading">
    <h2 id="settings-about-heading">About</h2>

    <div class="about-version">
      {#if appInfo}
        <div>Timesheet version {appInfo.version}</div>
      {:else if appInfoError}
        <div>Version unavailable</div>
      {:else}
        <div role="status">Loading version…</div>
      {/if}
    </div>

    <div class="about-links">
      <a
        href="https://github.com/oyvindh/timesheet"
        target="_blank"
        rel="noopener noreferrer"
      >
        Documentation
      </a>
      <a
        href="https://github.com/oyvindh/timesheet/blob/main/LICENSE"
        target="_blank"
        rel="noopener noreferrer"
      >
        License
      </a>
    </div>

    <p class="section-help">Updates are not supported in this build.</p>
  </section>
</div>

<ConfirmDialog
  show={showRemoveConfirm}
  title="Remove Jira configuration?"
  message="This removes the saved Jira URL, account, token, and project selection from this computer. Timesheet will restart in local-only mode after the next launch."
  confirmLabel="Remove"
  cancelLabel="Cancel"
  destructive={true}
  busy={removingConfig}
  error={removeError || undefined}
  onConfirm={() => void confirmRemoveJiraConfig()}
  onCancel={closeRemoveConfirm}
/>

<style>
  .settings-view {
    flex: 1;
    width: 100%;
    min-height: 0;
    min-width: 0;
    height: 100%;
    overflow-y: auto;
    padding: var(--space-4);
    background: var(--bg-primary);
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: var(--space-4);
    align-content: start;
    align-items: start;
    box-sizing: border-box;
  }

  .settings-card {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-4);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: var(--text-base);
    font-weight: 600;
    color: var(--text);
  }

  .section-help,
  .help-text {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .help-text {
    margin-top: var(--space-1);
  }

  .help-text a {
    color: var(--accent);
    text-decoration: none;
  }

  .help-text a:hover {
    text-decoration: underline;
  }

  .form-group,
  .field-group {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    border: none;
  }

  .form-group > label,
  .field-group > legend {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text);
  }

  .field-group > legend {
    margin-bottom: var(--space-2);
    padding: 0;
  }

  .checkbox-label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 32px;
    cursor: pointer;
    font-size: var(--text-sm);
    font-weight: 500;
  }

  .checkbox-label input[type='checkbox'] {
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
    cursor: pointer;
  }

  .radio-group {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .theme-group {
    flex-direction: row;
    flex-wrap: wrap;
    gap: var(--space-4);
  }

  .radio-label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 32px;
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .radio-label input[type='radio'] {
    accent-color: var(--accent);
    cursor: pointer;
  }

  .config-status {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    padding: var(--space-3);
    background: var(--surface-muted);
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
  }

  .config-status.error-state {
    border-color: var(--danger);
  }

  .status-indicator {
    width: 10px;
    height: 10px;
    margin-top: 4px;
    border-radius: 50%;
    flex-shrink: 0;
    background: var(--text-faint);
  }

  .status-indicator.connected {
    background: var(--success);
  }

  .status-indicator.error {
    background: var(--danger);
  }

  .status-indicator.verifying {
    background: var(--warning);
    animation: pulse 1s ease-in-out infinite;
  }

  @keyframes pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.4;
    }
  }

  .status-body {
    flex: 1;
    min-width: 0;
  }

  .status-text {
    font-weight: 500;
    color: var(--text);
  }

  .status-text-error {
    color: var(--danger);
  }

  .status-subtext {
    margin-top: 2px;
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .status-subtext-error {
    color: var(--danger);
  }

  .retry-btn {
    margin-left: auto;
  }

  .jira-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    background: var(--surface-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }

  .oauth-section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3);
    background: var(--accent-soft);
    border-radius: var(--radius-sm);
  }

  .oauth-info {
    padding: var(--space-3);
    background: var(--surface);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
  }

  .oauth-info code {
    display: block;
    margin-top: var(--space-1);
    padding: var(--space-1) var(--space-2);
    background: var(--surface-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-xs);
  }

  .oauth-button,
  .cancel-btn {
    align-self: flex-start;
  }

  .button-group {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .project-actions {
    margin-top: calc(-1 * var(--space-2));
  }

  .result-message {
    padding: var(--space-3);
    background: var(--success-soft);
    border: 1px solid var(--success);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .result-message.error {
    background: var(--danger-soft);
    border-color: var(--danger);
    color: var(--danger);
  }

  .inline-result {
    margin-top: var(--space-3);
  }

  .restart-note {
    margin: 0;
    padding: var(--space-3);
    background: var(--warning-soft);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    color: var(--text);
  }

  .manual-project-entry {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-3);
    border: 1px dashed var(--border);
    border-radius: var(--radius-sm);
  }

  .manual-project-entry > label {
    font-size: var(--text-sm);
    font-weight: 500;
  }

  .manual-row {
    display: flex;
    gap: var(--space-2);
  }

  .manual-row .input {
    flex: 1;
    min-width: 0;
  }

  .data-paths {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .path-label {
    margin-bottom: var(--space-1);
    font-size: var(--text-sm);
    font-weight: 500;
  }

  .path-value-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .path-value {
    flex: 1;
    min-width: 0;
    padding: var(--space-2) var(--space-3);
    background: var(--surface-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .state-text {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .inline-retry {
    margin-left: var(--space-2);
  }

  .data-explanation {
    padding-top: var(--space-1);
  }

  .data-explanation code {
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-xs);
  }

  .status-inline {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-1);
    font-size: var(--text-sm);
  }

  .permission-label {
    font-weight: 500;
  }

  .permission-status {
    color: var(--text-muted);
  }

  .permission-granted {
    color: var(--success);
  }

  .about-version {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: var(--text-sm);
  }

  .about-links {
    display: flex;
    gap: var(--space-4);
    font-size: var(--text-sm);
  }

  .about-links a {
    color: var(--accent);
    text-decoration: none;
  }

  .about-links a:hover {
    text-decoration: underline;
  }

  @media (max-width: 720px) {
    .settings-view {
      grid-template-columns: 1fr;
      padding: var(--space-3);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .status-indicator.verifying {
      animation: none;
    }
  }
</style>
