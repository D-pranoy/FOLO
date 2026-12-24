<!--
  How a source gets rid of its controller again. It has to be done at the
  machine (ADR-0008 D7), and for now with FOLO stopped: no request does it.
  With `POST /system/leave` (ADR-0056) a button belongs here instead.
-->
<script lang="ts">
</script>

<p>
  To release it, stop FOLO on this computer, run <code>folo pair reset</code>, and start FOLO again. Then unpair this
  computer on the controller too, under Sources.
</p>
