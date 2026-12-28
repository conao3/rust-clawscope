/-! Rules that turn session timestamps into the listed rows. `make generate` compiles the
definitions to `src/generated/`. All times are Unix milliseconds. -/

namespace Clawscope

inductive Status where
  | active
  | stopped
  deriving DecidableEq

structure Entry where
  key : String
  updatedAt : Int
  deriving DecidableEq

structure Row where
  key : String
  updatedAt : Int
  status : Status
  lastActive : String
  deriving DecidableEq

/-- A session is active while its age is below this window. -/
def activeWindow : Int := 300000

/-- The furthest that a timestamp may lie in the future. -/
def maxClockSkew : Int := 300000

/-- Whether a timestamp is in the past or within the allowed clock skew. -/
def isPlausible (now updatedAt : Int) : Bool :=
  decide (updatedAt - now ≤ maxClockSkew)

def statusOfAge (age : Int) : Status :=
  if age < activeWindow then .active else .stopped

def countAgo (count : Int) (unit : String) : String :=
  if count = 1 then s!"1 {unit} ago" else s!"{count} {unit}s ago"

def relativeSeconds (seconds : Int) : String :=
  if seconds < 6 then "just now"
  else if seconds < 60 then countAgo seconds "second"
  else if seconds < 3600 then countAgo (seconds / 60) "minute"
  else if seconds < 86400 then countAgo (seconds / 3600) "hour"
  else countAgo (seconds / 86400) "day"

def relativeTime (age : Int) : String :=
  relativeSeconds (age / 1000)

/-- Newest first, then by key. -/
def precedes (a b : Entry) : Bool :=
  decide (b.updatedAt < a.updatedAt) || (decide (a.updatedAt = b.updatedAt) && decide (a.key ≤ b.key))

def hasStatus (now : Int) (status : Option Status) (entry : Entry) : Bool :=
  match status with
  | none => true
  | some status => decide (statusOfAge (now - entry.updatedAt) = status)

def takeLimit (limit : Option Nat) (entries : List Entry) : List Entry :=
  match limit with
  | none => entries
  | some limit => entries.take limit

/-- The entries of the wanted status in listing order, cut to the limit. -/
def select (now : Int) (status : Option Status) (limit : Option Nat) (entries : List Entry) :
    List Entry :=
  takeLimit limit ((entries.filter (hasStatus now status)).mergeSort precedes)

def rowOf (now : Int) (entry : Entry) : Row :=
  { key := entry.key
    updatedAt := entry.updatedAt
    status := statusOfAge (now - entry.updatedAt)
    lastActive := relativeTime (now - entry.updatedAt) }

def listRows (now : Int) (status : Option Status) (limit : Option Nat) (entries : List Entry) :
    List Row :=
  (select now status limit entries).map (rowOf now)

/-! The theorems place their inputs next to the thresholds, as `300000 + offset`, so that the small
random inputs of `Audit.lean` fall on both sides. An offset ranges over every integer. -/

theorem isPlausible_iff (now offset : Int) :
    isPlausible now (now + 300000 + offset) = true ↔ offset ≤ 0 := by
  unfold isPlausible maxClockSkew
  rw [decide_eq_true_iff]
  omega

theorem active_iff (offset : Int) : statusOfAge (300000 + offset) = .active ↔ offset < 0 := by
  unfold statusOfAge activeWindow
  split <;> simp <;> omega

theorem countAgo_one (unit : String) : countAgo 1 unit = s!"1 {unit} ago" := by
  simp [countAgo]

theorem countAgo_many (count : Int) (unit : String) (h : count ≠ 1) :
    countAgo count unit = s!"{count} {unit}s ago" := by
  simp [countAgo, h]

theorem just_now (offset : Nat) : relativeSeconds (5 - offset) = "just now" := by
  unfold relativeSeconds
  split
  next => rfl
  next => omega

theorem seconds_ago (count : Fin 54) :
    relativeSeconds (count.val + 6) = countAgo (count.val + 6) "second" := by
  have := count.isLt
  unfold relativeSeconds
  rw [ite_eq_right (by omega), ite_eq_left (by omega)]

theorem minutes_ago (count : Fin 59) (rest : Fin 60) :
    relativeSeconds ((count.val + 1) * 60 + rest.val) = countAgo (count.val + 1) "minute" := by
  have := count.isLt
  have := rest.isLt
  unfold relativeSeconds
  rw [ite_eq_right (by omega), ite_eq_right (by omega), ite_eq_left (by omega)]
  congr 1
  omega

theorem hours_ago (count : Fin 23) (minute second : Fin 60) :
    relativeSeconds ((count.val + 1) * 3600 + minute.val * 60 + second.val) =
      countAgo (count.val + 1) "hour" := by
  have := count.isLt
  have := minute.isLt
  have := second.isLt
  unfold relativeSeconds
  rw [ite_eq_right (by omega), ite_eq_right (by omega), ite_eq_right (by omega), ite_eq_left (by omega)]
  congr 1
  omega

theorem days_ago (count : Nat) (hour : Fin 24) (second : Fin 3600) :
    relativeSeconds ((count + 1) * 86400 + hour.val * 3600 + second.val) =
      countAgo (count + 1) "day" := by
  have := hour.isLt
  have := second.isLt
  unfold relativeSeconds
  rw [ite_eq_right (by omega), ite_eq_right (by omega), ite_eq_right (by omega), ite_eq_right (by omega)]
  congr 1
  omega

/-- The first and the last second of the count one of each unit. -/
theorem unit_boundaries :
    (relativeSeconds 60 = countAgo 1 "minute" ∧ relativeSeconds 119 = countAgo 1 "minute") ∧
      (relativeSeconds 3600 = countAgo 1 "hour" ∧ relativeSeconds 7199 = countAgo 1 "hour") ∧
      (relativeSeconds 86400 = countAgo 1 "day" ∧ relativeSeconds 172799 = countAgo 1 "day") := by
  decide

theorem millisecond_boundary :
    relativeTime 5999 = "just now" ∧ relativeTime 6000 = countAgo 6 "second" := by
  decide

theorem relativeTime_drops_milliseconds (seconds : Int) (rest : Fin 1000) :
    relativeTime (seconds * 1000 + rest.val) = relativeSeconds seconds := by
  have := rest.isLt
  unfold relativeTime
  congr 1
  omega

theorem precedes_iff (a b : Entry) :
    precedes a b = true ↔
      b.updatedAt < a.updatedAt ∨ (a.updatedAt = b.updatedAt ∧ a.key ≤ b.key) := by
  simp [precedes]

theorem precedes_total (a b : Entry) : (precedes a b || precedes b a) = true := by
  simp only [Bool.or_eq_true, precedes_iff]
  rcases Int.lt_trichotomy a.updatedAt b.updatedAt with h | h | h
  next => exact .inr (.inl h)
  next =>
    rcases Std.le_total (a := a.key) (b := b.key) with k | k
    next => exact .inl (.inr ⟨h, k⟩)
    next => exact .inr (.inr ⟨h.symm, k⟩)
  next => exact .inl (.inl h)

theorem precedes_trans (a b c : Entry) (hab : precedes a b = true) (hbc : precedes b c = true) :
    precedes a c = true := by
  rw [precedes_iff] at *
  rcases hab with h | ⟨h, k⟩ <;> rcases hbc with h' | ⟨h', k'⟩
  next => exact .inl (by omega)
  next => exact .inl (by omega)
  next => exact .inl (by omega)
  next => exact .inr ⟨by omega, Std.le_trans k k'⟩

/-- Without a limit, the selection holds exactly the entries of the wanted status. -/
theorem select_perm (offset : Int) (status : Option Status) (entries : List Entry) :
    (select (300000 + offset) status none entries).Perm
      (entries.filter fun entry =>
        status.all fun wanted => wanted = statusOfAge (300000 + offset - entry.updatedAt)) := by
  have same : hasStatus (300000 + offset) status =
      fun entry => status.all fun wanted => wanted = statusOfAge (300000 + offset - entry.updatedAt) := by
    funext entry
    cases status <;> simp [hasStatus, eq_comm]
  rw [← same]
  exact List.mergeSort_perm _ _

theorem select_sorted (offset : Int) (status : Option Status) (limit : Option Nat)
    (entries : List Entry) :
    (select (300000 + offset) status limit entries).Pairwise fun a b => precedes a b = true := by
  have sorted := List.pairwise_mergeSort precedes_trans precedes_total
    (entries.filter (hasStatus (300000 + offset) status))
  cases limit with
  | none => exact sorted
  | some limit => exact sorted.sublist (List.take_sublist _ _)

/-- The limit keeps the first rows of the whole selection. -/
theorem select_limit (offset : Int) (status : Option Status) (limit : Nat) (entries : List Entry) :
    select (300000 + offset) status (some limit) entries =
      (select (300000 + offset) status none entries).take limit := rfl

theorem listRows_eq (offset : Int) (status : Option Status) (limit : Option Nat)
    (entries : List Entry) :
    listRows (300000 + offset) status limit entries =
      (select (300000 + offset) status limit entries).map fun entry =>
        { key := entry.key
          updatedAt := entry.updatedAt
          status := statusOfAge (300000 + offset - entry.updatedAt)
          lastActive := relativeTime (300000 + offset - entry.updatedAt) } := rfl

/-- Every active entry comes before every stopped one. -/
theorem active_first (now : Int) (a b : Entry) (h : precedes a b = true)
    (hb : statusOfAge (now - b.updatedAt) = .active) :
    statusOfAge (now - a.updatedAt) = .active := by
  rw [precedes_iff] at h
  have key (age : Int) : statusOfAge age = .active ↔ age < 300000 := by
    have := active_iff (age - 300000)
    rw [show 300000 + (age - 300000) = age by omega] at this
    exact this.trans (by omega)
  rw [key] at *
  omega

end Clawscope
