// mautrix-imessage - A Matrix-iMessage puppeting bridge.
// Copyright (C) 2024 Ludvig Rhodin
// Copyright (C) 2026 Jason LaGuidice
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.

package connector

import (
	"maunium.net/go/mautrix/bridgev2/database"
)

type PortalMetadata struct {
	ThreadID   string `json:"thread_id,omitempty"`
	SenderGuid string `json:"sender_guid,omitempty"` // Persistent iMessage group UUID
	GroupName  string `json:"group_name,omitempty"`  // iMessage cv_name for outbound routing
	IsSms      bool   `json:"is_sms,omitempty"`      // True if this portal routes through SMS
}

type GhostMetadata struct{}

type MessageMetadata struct {
	HasAttachments bool `json:"has_attachments,omitempty"`

	// SiblingUUID is set when a Matrix m.image with caption was split into two
	// iMessages (attachment + follow-up text). Stored on the primary DB row so
	// redact/unsend can remove both halves together.
	SiblingUUID string `json:"sibling_uuid,omitempty"`

	// ContinuationUUIDs holds the extra iMessages produced when one oversized
	// Matrix message had to be sent as several. Kept separate from SiblingUUID,
	// which pairs an attachment with its caption and holds exactly one UUID.
	// Without this a Matrix redaction would unsend only the first chunk, leaving
	// the rest on the recipient's device while Matrix shows the message deleted.
	ContinuationUUIDs []string `json:"continuation_uuids,omitempty"`

	// Text and UTF16Len cache the message body and its UTF-16 code-unit length
	// so outbound tapbacks (amrln / notification summary) and inline replies
	// (thread_originator_part "bp:0:len") supply non-zero, Apple-valid ranges.
	Text     string `json:"text,omitempty"`
	UTF16Len int    `json:"utf16_len,omitempty"`

	// PartIndex records the iMessage part index (message-part) when known.
	PartIndex *int `json:"part_index,omitempty"`
}

type UserLoginMetadata struct {
	Platform    string `json:"platform,omitempty"`
	ChatsSynced bool   `json:"chats_synced,omitempty"`
	WelcomeSent bool   `json:"welcome_sent,omitempty"`

	// Persisted rustpush state (restored across restarts)
	APSState    string `json:"aps_state,omitempty"`
	IDSUsers    string `json:"ids_users,omitempty"`
	IDSIdentity string `json:"ids_identity,omitempty"`
	DeviceID    string `json:"device_id,omitempty"`

	// Hardware key for cross-platform (non-macOS) operation.
	// Base64-encoded JSON HardwareConfig extracted from a real Mac.
	HardwareKey string `json:"hardware_key,omitempty"`

	// PreferredHandle is the user-chosen handle for outgoing messages
	// (e.g. "tel:+15551234567" or "mailto:user@example.com").
	PreferredHandle string `json:"preferred_handle,omitempty"`

	// Per-user feature toggles — overrides the global config when non-nil.
	// Set during the login flow; nil means "use global config default".
	VideoTranscoding           *bool   `json:"video_transcoding,omitempty"`
	HEICConversion             *bool   `json:"heic_conversion,omitempty"`
	CloudKitBackfill           *bool   `json:"cloudkit_backfill,omitempty"`
	DisableFaceTime            *bool   `json:"disable_facetime,omitempty"` // suppresses FaceTime call notices (FaceTime is notify-only)
	StatusKitNotifications     *bool   `json:"statuskit_notifications,omitempty"`
	StatusKitNotificationStyle *string `json:"statuskit_notification_style,omitempty"`

	// Per-user external CardDAV configuration (optional).
	// When set, used instead of iCloud contacts. The password is stored like
	// the Apple account tokens below: as a plain field in the bridge DB.
	CardDAVEmail    string `json:"carddav_email,omitempty"`
	CardDAVURL      string `json:"carddav_url,omitempty"`
	CardDAVUsername string `json:"carddav_username,omitempty"`
	CardDAVPassword string `json:"carddav_password,omitempty"`

	// CardDAVPasswordEncrypted is LEGACY: the AES-GCM ciphertext written by
	// older versions, encrypted with the bridge-wide carddav.key file. It is
	// only read by migrateLegacyCardDAVPassword, which moves it into
	// CardDAVPassword (or clears it) on LoadUserLogin. Never write it.
	CardDAVPasswordEncrypted string `json:"carddav_password_encrypted,omitempty"`

	// iCloud account persist data for TokenProvider restoration.
	// Allows CardDAV contacts and CloudKit to work across restarts.
	AccountUsername          string `json:"account_username,omitempty"`
	AccountHashedPasswordHex string `json:"account_hashed_password_hex,omitempty"`
	AccountPET               string `json:"account_pet,omitempty"`
	AccountADSID             string `json:"account_adsid,omitempty"`
	AccountDSID              string `json:"account_dsid,omitempty"`
	AccountSPDBase64         string `json:"account_spd_base64,omitempty"`

	// Cached MobileMe delegate JSON — seeded on restore so contacts work
	// without needing to refresh (which requires a still-valid PET).
	MmeDelegateJSON string `json:"mme_delegate_json,omitempty"`

	// Opaque rustpush account state for this login: the account record
	// (tokens with their real expirations) and the MobileMe delegate state,
	// as a base64 binary plist (rustpushgo get_account_persist_blob). Handed
	// back to RestoreTokenProvider so a restart reuses still-valid tokens
	// instead of an SRP login; the Account* fields above remain the fallback
	// for sessions that predate it. Ported from corten af1fe3e1.
	AccountPersistBlob string `json:"account_persist_blob,omitempty"`
}

func boolPtr(b bool) *bool    { return &b }
func strPtr(s string) *string { return &s }

func (c *IMConnector) GetDBMetaTypes() database.MetaTypes {
	return database.MetaTypes{
		Portal: func() any {
			return &PortalMetadata{}
		},
		Ghost: func() any {
			return &GhostMetadata{}
		},
		Message: func() any {
			return &MessageMetadata{}
		},
		Reaction: nil,
		UserLogin: func() any {
			return &UserLoginMetadata{}
		},
	}
}
