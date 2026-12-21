<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { api } from '../lib/api';
  import { preferences } from '../lib/stores';
  import type { JiraConfig, OAuthConfig } from '../lib/types';

  let syncResult = $state('');
  let testingNotification = $state(false);

  // App preferences
  let use24HourFormat = $state(false);
  preferences.subscribe(prefs => {
    use24HourFormat = prefs.use24HourFormat;
  });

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
  let projectsInput = $state('');
  let originalToken = '';

  function parseProjectsInput(raw: string): string[] {
    const seen = new Set<string>();
    const result: string[] = [];
    for (const part of raw.split(',')) {
      const key = part.trim().toUpperCase();
      if (key && !seen.has(key)) {
        seen.add(key);
        result.push(key);
      }
    }
    return result;
  }
  let testingConnection = $state(false);
  let connectionResult = $state('');
  let savingConfig = $state(false);

  // Live connection status (verified against Jira, not just "config exists")
  type ConnectionStatus = 'unknown' | 'verifying' | 'connected' | 'error';
  let connectionStatus: ConnectionStatus = $state('unknown');
  let connectionError = $state('');

  // OAuth configuration
  let oauthConfig: OAuthConfig = $state({
    client_id: '',
    client_secret: '',
  });
  let oauthInProgress = $state(false);
  let oauthResult = $state('');

  onMount(async () => {
    // Load Jira config
    await loadJiraConfig();
  });

  async function loadJiraConfig() {
    try {
      const config = await api.getJiraConfig();
      if (config) {
        jiraConfigured = true;
        jiraConfig = { ...config, projects: config.projects ?? [] };
        projectsInput = jiraConfig.projects.join(', ');
        originalToken = config.token;
        await verifyStoredConnection();
      }
    } catch (error) {
      console.error('Failed to load Jira config:', error);
    }
  }

  async function verifyStoredConnection() {
    connectionStatus = 'verifying';
    connectionError = '';
    try {
      await api.verifyJiraConnection();
      connectionStatus = 'connected';
    } catch (e) {
      connectionStatus = 'error';
      connectionError = e instanceof Error ? e.message : String(e);
    }
  }

  async function testConnection() {
    testingConnection = true;
    connectionResult = '';
    try {
      // Create a test config with the actual token
      const testConfig = {
        ...jiraConfig,
        token: jiraConfig.token === '***' ? '' : jiraConfig.token,
      };

      if (!testConfig.token) {
        connectionResult = 'Please enter a token or OAuth token first';
        return;
      }

      const result = await api.testJiraConnection(testConfig);
      connectionResult = result;
    } catch (error) {
      connectionResult = `Connection test failed: ${error}`;
    } finally {
      testingConnection = false;
    }
  }

  async function saveJiraConfig() {
    savingConfig = true;
    try {
      // Only save if token was actually changed (not the placeholder)
      const projects = parseProjectsInput(projectsInput);
      const configToSave = {
        ...jiraConfig,
        projects,
        token: jiraConfig.token === '***' ? originalToken : jiraConfig.token,
      };

      await api.saveJiraConfig(configToSave);
      jiraConfig = { ...configToSave };
      jiraConfigured = true;
      showJiraForm = false;
      originalToken = jiraConfig.token;
      syncResult = 'Jira configuration saved successfully. Restart the app to use the new configuration.';
      await verifyStoredConnection();
    } catch (error) {
      syncResult = `Failed to save configuration: ${error}`;
    } finally {
      savingConfig = false;
    }
  }

  async function removeJiraConfig() {
    if (!confirm('Are you sure you want to remove the Jira configuration?')) {
      return;
    }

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
      projectsInput = '';
      originalToken = '';
      syncResult = 'Jira configuration removed. Restart the app to work in local-only mode.';
    } catch (error) {
      syncResult = `Failed to remove configuration: ${error}`;
    }
  }

  async function startOAuthFlow() {
    if (!oauthConfig.client_id || !oauthConfig.client_secret) {
      oauthResult = 'Please enter both Client ID and Client Secret';
      return;
    }

    oauthInProgress = true;
    oauthResult = 'Opening browser for authorization...';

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

      // Save the configuration
      await saveJiraConfig();
    } catch (error) {
      oauthResult = `OAuth failed: ${error}`;
    } finally {
      oauthInProgress = false;
    }
  }

  async function testNotification() {
    testingNotification = true;
    try {
      await invoke('test_sleep_notification');
    } catch (error) {
      console.error('Failed to test notification:', error);
    } finally {
      testingNotification = false;
    }
  }
</script>

<div class="settings-view">
  <h1>Settings</h1>

  <div class="settings-section">
    <h2>App Preferences</h2>

    <div class="form-group">
      <label class="checkbox-label">
        <input
          type="checkbox"
          bind:checked={use24HourFormat}
          onchange={() => preferences.setUse24Hour(use24HourFormat)}
        />
        Use 24-hour time format
      </label>
      <div class="help-text">
        When enabled, times will be displayed in 24-hour format (e.g., 13:00 instead of 1:00 PM)
      </div>
    </div>

    <div class="form-group">
      <h3>Notifications</h3>
      <button onclick={testNotification} disabled={testingNotification}>
        {testingNotification ? 'Sending...' : '🔔 Test Sleep Notification'}
      </button>
      <div class="help-text">
        Test how the notification will appear when your computer wakes from sleep
      </div>
    </div>
  </div>

  <div class="settings-section">
    <h2>Jira Integration</h2>

    {#if jiraConfigured && !showJiraForm}
      <div class={{ 'config-status': true, 'error-state': connectionStatus === 'error' }}>
        <div class="status-indicator {connectionStatus}"></div>
        <div>
          {#if connectionStatus === 'verifying'}
            <div class="status-text">Verifying connection to {jiraConfig.url}…</div>
          {:else if connectionStatus === 'connected'}
            <div class="status-text">Connected to {jiraConfig.url}</div>
            <div class="status-subtext">User: {jiraConfig.user}</div>
            <div class="status-subtext">Projects: {jiraConfig.projects.length > 0 ? jiraConfig.projects.join(', ') : 'All projects'}</div>
          {:else if connectionStatus === 'error'}
            <div class="status-text status-text-error">Cannot reach {jiraConfig.url}</div>
            <div class="status-subtext status-subtext-error">{connectionError}</div>
          {:else}
            <div class="status-text">Configured for {jiraConfig.url}</div>
            <div class="status-subtext">User: {jiraConfig.user}</div>
            <div class="status-subtext">Projects: {jiraConfig.projects.length > 0 ? jiraConfig.projects.join(', ') : 'All projects'}</div>
          {/if}
        </div>
        {#if connectionStatus === 'error'}
          <button class="retry-btn" onclick={verifyStoredConnection}>Retry</button>
        {/if}
      </div>

      <div class="button-group">
        <button onclick={() => showJiraForm = true}>Edit Configuration</button>
        <button class="danger" onclick={removeJiraConfig}>Remove Configuration</button>
      </div>
    {:else if showJiraForm || !jiraConfigured}
      <div class="jira-form">
        <div class="form-group">
          <label for="jiraUrl">Jira URL:</label>
          <input
            id="jiraUrl"
            type="url"
            placeholder="https://your-domain.atlassian.net"
            bind:value={jiraConfig.url}
          />
        </div>

        <div class="form-group">
          <label for="jiraUser">Email / Username:</label>
          <input
            id="jiraUser"
            type="text"
            placeholder="your-email@example.com"
            bind:value={jiraConfig.user}
          />
        </div>

        <div class="form-group">
          <label for="jiraProjects">Projects / Spaces:</label>
          <input
            id="jiraProjects"
            type="text"
            placeholder="All projects (e.g. TIME, BTS)"
            bind:value={projectsInput}
          />
          <div class="help-text">
            Comma-separated Jira project keys to fetch issues from. Leave empty for all projects. Restart the app after saving.
          </div>
        </div>

        <div class="form-group">
          <div class="group-label">Authentication Type:</div>
          <div class="radio-group">
            <label class="radio-label">
              <input
                type="radio"
                bind:group={jiraConfig.auth_type}
                value="token"
              />
              API Token (Recommended)
            </label>
            <label class="radio-label">
              <input
                type="radio"
                bind:group={jiraConfig.auth_type}
                value="oauth"
              />
              OAuth 2.0
            </label>
          </div>
        </div>

        {#if jiraConfig.auth_type === 'oauth'}
          <div class="oauth-section">
            <div class="help-text">
              You need to create an OAuth 2.0 (3LO) app in your Atlassian account first.
              <a href="https://developer.atlassian.com/console/myapps/" target="_blank">
                Create OAuth app
              </a>
            </div>

            <div class="form-group">
              <label for="oauthClientId">Client ID:</label>
              <input
                id="oauthClientId"
                type="text"
                placeholder="Enter your OAuth Client ID"
                bind:value={oauthConfig.client_id}
              />
            </div>

            <div class="form-group">
              <label for="oauthClientSecret">Client Secret:</label>
              <input
                id="oauthClientSecret"
                type="password"
                placeholder="Enter your OAuth Client Secret"
                bind:value={oauthConfig.client_secret}
              />
            </div>

            <div class="oauth-info">
              <strong>Important:</strong> Set your OAuth app's callback URL to:
              <code>http://127.0.0.1:8080/callback</code>
            </div>

            <button class="oauth-button" onclick={startOAuthFlow} disabled={oauthInProgress}>
              {oauthInProgress ? 'Connecting...' : '🔗 Connect with Atlassian OAuth'}
            </button>

            {#if oauthResult}
              <div class={{ 'result-message': true, error: oauthResult.includes('failed') }}>
                {oauthResult}
              </div>
            {/if}
          </div>
        {:else}
          <div class="form-group">
            <label for="jiraToken">API Token:</label>
            <input
              id="jiraToken"
              type="password"
              placeholder="Enter your Jira API token"
              bind:value={jiraConfig.token}
            />
            <div class="help-text">
              <a href="https://id.atlassian.com/manage-profile/security/api-tokens" target="_blank">
                Generate API token
              </a>
            </div>
          </div>
        {/if}

        {#if jiraConfig.auth_type === 'token'}
          <div class="button-group">
            <button onclick={testConnection} disabled={testingConnection}>
              {testingConnection ? 'Testing...' : 'Test Connection'}
            </button>
            <button class="primary" onclick={saveJiraConfig} disabled={savingConfig}>
              {savingConfig ? 'Saving...' : 'Save Configuration'}
            </button>
            {#if jiraConfigured}
              <button onclick={() => showJiraForm = false}>Cancel</button>
            {/if}
          </div>
        {/if}

        {#if connectionResult}
          <div class={{ 'result-message': true, error: connectionResult.includes('failed') }}>
            {connectionResult}
          </div>
        {/if}
      </div>
    {/if}

    {#if syncResult}
      <div class={{ 'result-message': true, error: syncResult.includes('failed') }}>
        {syncResult}
      </div>
    {/if}
  </div>
</div>

<style>
  .settings-view {
    padding: 20px;
    max-width: 800px;
    margin: 0 auto;
    height: 100%;
    overflow-y: auto;
  }

  h1 {
    margin: 0 0 24px 0;
    font-size: 24px;
    font-weight: 600;
  }

  .settings-section {
    margin-bottom: 32px;
    padding-bottom: 24px;
    border-bottom: 1px solid var(--border-color);
  }

  .settings-section:last-child {
    border-bottom: none;
  }

  h2 {
    margin: 0 0 16px 0;
    font-size: 16px;
    font-weight: 600;
    color: var(--text-secondary);
  }

  label,
  .group-label {
    font-weight: 500;
    min-width: 100px;
  }

  .checkbox-label {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
    font-weight: 500;
    min-width: unset;
  }

  .checkbox-label input[type="checkbox"] {
    width: 18px;
    height: 18px;
    cursor: pointer;
  }

  .help-text {
    margin-top: 6px;
    margin-left: 26px;
    font-size: 13px;
    color: var(--text-secondary);
  }

  input[type="text"],
  input[type="url"],
  input[type="password"] {
    padding: 6px 12px;
    border: 1px solid var(--border-color);
    border-radius: 6px;
    background: var(--bg-primary);
    font-size: 14px;
    flex: 1;
  }

  .config-status {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px;
    background: var(--bg-secondary);
    border-radius: 8px;
    margin-bottom: 16px;
  }

  .config-status.error-state {
    border: 1px solid rgba(255, 59, 48, 0.35);
  }

  .status-indicator {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    flex-shrink: 0;
    background: #8e8e93; /* unknown */
  }

  .status-indicator.connected {
    background: #30d158;
  }

  .status-indicator.error {
    background: #ff3b30;
  }

  .status-indicator.verifying {
    background: #ff9f0a;
    animation: pulse 1s ease-in-out infinite;
  }

  @keyframes pulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.4; }
  }

  .config-status {
    align-items: flex-start;
  }

  .status-text {
    font-weight: 500;
    color: var(--text-primary);
  }

  .status-text-error {
    color: #ff3b30;
  }

  .status-subtext {
    font-size: 12px;
    color: var(--text-secondary);
    margin-top: 2px;
  }

  .status-subtext-error {
    color: #ff3b30;
    opacity: 0.85;
  }

  .retry-btn {
    margin-left: auto;
    padding: 4px 10px;
    font-size: 12px;
  }

  .jira-form {
    padding: 16px;
    background: var(--bg-secondary);
    border-radius: 8px;
  }

  .form-group {
    margin-bottom: 16px;
  }

  .form-group label {
    display: block;
    margin-bottom: 6px;
    font-weight: 500;
    font-size: 13px;
    color: var(--text-primary);
  }

  .radio-group {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .radio-label {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: auto;
    font-weight: normal;
    cursor: pointer;
  }

  .radio-label input[type="radio"] {
    cursor: pointer;
  }

  .help-text {
    margin-top: 4px;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .help-text a {
    color: #007aff;
    text-decoration: none;
  }

  .help-text a:hover {
    text-decoration: underline;
  }

  .button-group {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  button {
    padding: 8px 16px;
    background: var(--button-bg);
    border: 1px solid var(--border-color);
    border-radius: 6px;
    cursor: pointer;
    font-size: 14px;
    font-weight: 500;
    transition: background 0.15s;
  }

  button:hover:not(:disabled) {
    background: var(--button-hover-bg);
  }

  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  button.primary {
    background: #007aff;
    color: white;
    border-color: #007aff;
  }

  button.primary:hover:not(:disabled) {
    background: #0051d5;
  }

  button.danger {
    color: #ff3b30;
  }

  .result-message {
    margin-top: 16px;
    padding: 12px;
    background: var(--success-bg);
    border: 1px solid var(--success-border);
    border-radius: 6px;
    font-size: 13px;
  }

  .result-message.error {
    background: var(--error-bg);
    border-color: var(--error-border);
    color: var(--error-text);
  }

  .oauth-section {
    background: rgba(0, 122, 255, 0.05);
    padding: 16px;
    border-radius: 8px;
    margin-top: 12px;
  }

  .oauth-info {
    padding: 12px;
    background: var(--bg-primary);
    border-radius: 6px;
    margin: 12px 0;
    font-size: 13px;
  }

  .oauth-info code {
    display: block;
    padding: 6px 8px;
    background: var(--bg-secondary);
    border: 1px solid var(--border-color);
    border-radius: 4px;
    font-family: 'SF Mono', Monaco, monospace;
    font-size: 12px;
    margin-top: 6px;
  }

  .oauth-button {
    width: 100%;
    padding: 12px;
    background: #0052cc;
    color: white;
    border: none;
    border-radius: 6px;
    font-size: 15px;
    font-weight: 600;
    cursor: pointer;
  }

  .oauth-button:hover:not(:disabled) {
    background: #0747a6;
  }

  .oauth-button:disabled {
    opacity: 0.6;
  }
</style>
