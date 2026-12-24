import Clawscope
import Leanassay

set_option assay.failOnHole true
set_option assay.samples 300

#assay Clawscope.countAgo Clawscope.relativeSeconds Clawscope.relativeTime using
  Clawscope.countAgo_one Clawscope.countAgo_many Clawscope.just_now Clawscope.seconds_ago
  Clawscope.minutes_ago Clawscope.hours_ago Clawscope.days_ago Clawscope.unit_boundaries
  Clawscope.millisecond_boundary Clawscope.relativeTime_drops_milliseconds
